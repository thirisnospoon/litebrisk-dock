//! Packing bytes with what Windows has for it.

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_DATA};
use windows::Win32::Storage::Compression::{
    COMPRESS_ALGORITHM, COMPRESS_ALGORITHM_LZMS, COMPRESS_ALGORITHM_XPRESS, COMPRESSOR_HANDLE,
    CloseCompressor, CloseDecompressor, Compress, CreateCompressor, CreateDecompressor,
    DECOMPRESSOR_HANDLE, Decompress,
};

use crate::error::Context;
use crate::{Error, Result};

const PACK: &str = "pack the data";
const UNPACK: &str = "unpack the data";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Small, and slow to pack.
    Small,
    Fast,
}

impl Method {
    fn algorithm(self) -> COMPRESS_ALGORITHM {
        match self {
            Self::Small => COMPRESS_ALGORITHM_LZMS,
            Self::Fast => COMPRESS_ALGORITHM_XPRESS,
        }
    }
}

struct Packer(COMPRESSOR_HANDLE);

impl Drop for Packer {
    fn drop(&mut self) {
        // SAFETY: a handle this type opened, closed once.
        let _ = unsafe { CloseCompressor(self.0) };
    }
}

struct Unpacker(DECOMPRESSOR_HANDLE);

impl Drop for Unpacker {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { CloseDecompressor(self.0) };
    }
}

pub fn pack(bytes: &[u8], method: Method) -> Result<Vec<u8>> {
    let mut packer = COMPRESSOR_HANDLE::default();
    // SAFETY: a valid out pointer.
    unsafe { CreateCompressor(method.algorithm(), None, &mut packer) }.context(PACK)?;
    let packer = Packer(packer);
    let from = Some(bytes.as_ptr().cast());
    let mut size = 0;
    // SAFETY: with no room it only tells how much it needs at most.
    let asked = unsafe { Compress(packer.0, from, bytes.len(), None, 0, &mut size) };
    if let Err(error) = asked
        && error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
    {
        return Err(Error::new(PACK, &error));
    }
    let mut packed = vec![0u8; size];
    let to = Some(packed.as_mut_ptr().cast());
    // SAFETY: both buffers come with their lengths.
    unsafe { Compress(packer.0, from, bytes.len(), to, packed.len(), &mut size) }.context(PACK)?;
    packed.truncate(size);
    Ok(packed)
}

/// Fills `into` with what was packed; an error unless that is exactly as much.
pub fn unpack(packed: &[u8], method: Method, into: &mut [u8]) -> Result<()> {
    let mut unpacker = DECOMPRESSOR_HANDLE::default();
    // SAFETY: a valid out pointer.
    unsafe { CreateDecompressor(method.algorithm(), None, &mut unpacker) }.context(UNPACK)?;
    let unpacker = Unpacker(unpacker);
    let mut size = 0;
    // SAFETY: both buffers come with their lengths; `size` is a valid out pointer.
    unsafe {
        Decompress(
            unpacker.0,
            Some(packed.as_ptr().cast()),
            packed.len(),
            Some(into.as_mut_ptr().cast()),
            into.len(),
            Some(&mut size),
        )
    }
    .context(UNPACK)?;
    if size != into.len() {
        return Err(Error::from_code(UNPACK, ERROR_INVALID_DATA.to_hresult()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_packed_comes_back() {
        let bytes: Vec<u8> = (0..100_000u32).map(|n| (n / 700) as u8).collect();
        for method in [Method::Small, Method::Fast] {
            let packed = pack(&bytes, method).unwrap();
            assert!(packed.len() < bytes.len() / 4);
            let mut back = vec![0; bytes.len()];
            unpack(&packed, method, &mut back).unwrap();
            assert!(back == bytes);
        }
    }

    #[test]
    fn damaged_or_shorter_data_is_an_error() {
        let packed = pack(&[7; 5000], Method::Fast).unwrap();
        let mut back = vec![0; 5000];
        assert!(unpack(&packed[..packed.len() - 1], Method::Fast, &mut back).is_err());
        assert!(unpack(&packed, Method::Fast, &mut [0; 6000]).is_err());
        assert!(unpack(b"not packed", Method::Fast, &mut back).is_err());
    }
}
