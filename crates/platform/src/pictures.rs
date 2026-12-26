//! Pictures and pages of PDF files as pixels.

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::InMemoryRandomAccessStream;
use windows::Win32::Foundation::{
    GENERIC_READ, GENERIC_WRITE, WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder, IWICBitmapEncoder, IWICBitmapFrameEncode,
    IWICBitmapSource, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeCustom, WICBitmapTransformFlipHorizontal, WICBitmapTransformOptions,
    WICBitmapTransformRotate0, WICBitmapTransformRotate90, WICBitmapTransformRotate180,
    WICBitmapTransformRotate270, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToUInt32};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::{HSTRING, Interface, w};

use crate::error::Context;
use crate::shell::Pixels;
use crate::{Error, Result};

/// The largest side of what is asked for; the caller's screen is smaller.
const MAX_SIDE: u32 = 8192;

/// A picture made to fit, and how large it is in its file.
#[derive(Debug)]
pub struct Picture {
    pub pixels: Pixels,
    pub full: (u32, u32),
}

/// The picture in the file at `path`, no larger than `room`. An error when Windows has no
/// decoder for it. Of several pictures in a file, the first.
pub fn read(path: &str, room: (u32, u32)) -> Result<Picture> {
    const OPEN: &str = "open the picture";
    let factory = factory()?;
    let path = HSTRING::from(path);
    // SAFETY: the name outlives the call; any decoder may read the file.
    let decoder = unsafe {
        factory.CreateDecoderFromFilename(&path, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
    }
    .context(OPEN)?;
    decode(&factory, &decoder, room)
}

/// The picture in `file`, the whole contents of one.
pub fn read_bytes(file: &[u8]) -> Result<Pixels> {
    const OPEN: &str = "open a picture in memory";
    let factory = factory()?;
    // SAFETY: a plain call on a live interface.
    let stream = unsafe { factory.CreateStream() }.context(OPEN)?;
    // SAFETY: the stream only reads the bytes, and is gone before this function ends.
    unsafe { stream.InitializeFromMemory(file) }.context(OPEN)?;
    // SAFETY: a live stream; any decoder may read it.
    let decoder = unsafe {
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    }
    .context(OPEN)?;
    Ok(decode(&factory, &decoder, (MAX_SIDE, MAX_SIDE))?.pixels)
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: plain in-process activation; the caller entered an apartment.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .context("start reading pictures")
}

fn decode(
    factory: &IWICImagingFactory,
    decoder: &IWICBitmapDecoder,
    room: (u32, u32),
) -> Result<Picture> {
    const READ: &str = "read the picture";
    // SAFETY: plain calls on live interfaces, here and below.
    let frame = unsafe { decoder.GetFrame(0) }.context(READ)?;
    let turn = orientation(&frame).unwrap_or(1);
    let lies = turn >= 5;
    let (mut width, mut height) = (0, 0);
    // SAFETY: two valid out pointers.
    unsafe { frame.GetSize(&mut width, &mut height) }.context(READ)?;
    let room = if lies { (room.1, room.0) } else { room };
    let (to_width, to_height) = fit((width, height), room);
    // SAFETY: as above.
    let scaler = unsafe { factory.CreateBitmapScaler() }.context(READ)?;
    // SAFETY: the source is live and the size is not empty.
    unsafe {
        scaler.Initialize(
            &frame,
            to_width,
            to_height,
            WICBitmapInterpolationModeHighQualityCubic,
        )
    }
    .context(READ)?;
    // SAFETY: as above.
    let converter = unsafe { factory.CreateFormatConverter() }.context(READ)?;
    // SAFETY: a live source and a known format; no palette is needed for it.
    unsafe {
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    }
    .context(READ)?;
    let upright = if turn == 1 {
        converter.cast::<IWICBitmapSource>().context(READ)?
    } else {
        // Turning reads the source out of order, which is slow unless it is in memory.
        // SAFETY: as above.
        let whole = unsafe { factory.CreateBitmapFromSource(&converter, WICBitmapCacheOnLoad) }
            .context(READ)?;
        // SAFETY: as above.
        let rotator = unsafe { factory.CreateBitmapFlipRotator() }.context(READ)?;
        // SAFETY: a live source and a known way to turn it.
        unsafe { rotator.Initialize(&whole, turned(turn)) }.context(READ)?;
        rotator.cast().context(READ)?
    };
    let (to_width, to_height) = if lies {
        (to_height, to_width)
    } else {
        (to_width, to_height)
    };
    let stride = to_width * 4;
    let mut data = vec![0; stride as usize * to_height as usize];
    // SAFETY: no rectangle means the whole picture, for which the buffer has room.
    unsafe { upright.CopyPixels(std::ptr::null(), stride, &mut data) }.context(READ)?;
    Ok(Picture {
        pixels: Pixels {
            width: to_width,
            height: to_height,
            data,
        },
        full: if lies {
            (height, width)
        } else {
            (width, height)
        },
    })
}

/// How a camera was held, from 1 to 8 as EXIF counts.
fn orientation(frame: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode) -> Option<u32> {
    // SAFETY: plain calls on live interfaces, here and below; a format without metadata fails.
    let metadata = unsafe { frame.GetMetadataQueryReader() }.ok()?;
    let mut value = PROPVARIANT::default();
    // SAFETY: a name that outlives the call and a valid out value, which frees itself.
    unsafe { metadata.GetMetadataByName(w!("System.Photo.Orientation"), &mut value) }.ok()?;
    // SAFETY: an initialized value.
    let turn = unsafe { PropVariantToUInt32(&value) }.ok()?;
    (1..=8).contains(&turn).then_some(turn)
}

fn turned(orientation: u32) -> WICBitmapTransformOptions {
    let mirrored = |turn: WICBitmapTransformOptions| {
        WICBitmapTransformOptions(turn.0 | WICBitmapTransformFlipHorizontal.0)
    };
    match orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => mirrored(WICBitmapTransformRotate180),
        5 => mirrored(WICBitmapTransformRotate270),
        6 => WICBitmapTransformRotate90,
        7 => mirrored(WICBitmapTransformRotate90),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// `size` made smaller to fit `room`, never larger.
#[must_use]
pub fn fit(size: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let part = |room: u32, size: u32| f64::from(room.clamp(1, MAX_SIDE)) / f64::from(size.max(1));
    let scale = part(room.0, size.0).min(part(room.1, size.1)).min(1.0);
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (scaled(size.0), scaled(size.1))
}

/// A PNG file that is written from the top, some rows at a time.
#[derive(Debug)]
pub struct Png {
    frame: IWICBitmapFrameEncode,
    encoder: IWICBitmapEncoder,
    width: usize,
    row: Vec<u8>,
}

impl Png {
    /// Starts the file at `path`.
    pub fn create(path: &str, (width, height): (u32, u32)) -> Result<Self> {
        const START: &str = "start the picture file";
        let factory = factory()?;
        // SAFETY: plain calls on live interfaces, here and below.
        let stream = unsafe { factory.CreateStream() }.context(START)?;
        // SAFETY: the name outlives the call.
        unsafe { stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0) }
            .context(START)?;
        // SAFETY: a known format, and any maker of the encoder.
        let encoder = unsafe { factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()) }
            .context(START)?;
        // SAFETY: a live stream.
        unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache) }.context(START)?;
        let (mut frame, mut options) = (None, None);
        // SAFETY: two valid out pointers.
        unsafe { encoder.CreateNewFrame(&mut frame, &mut options) }.context(START)?;
        let frame = frame.ok_or_else(|| Error::last(START))?;
        // SAFETY: the options of this frame.
        unsafe { frame.Initialize(options.as_ref()) }.context(START)?;
        // SAFETY: as above.
        unsafe { frame.SetSize(width, height) }.context(START)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        // SAFETY: a valid pointer; the encoder answers with the nearest format it has.
        unsafe { frame.SetPixelFormat(&mut format) }.context(START)?;
        if format != GUID_WICPixelFormat24bppBGR {
            return Err(Error::from_code(START, WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT));
        }
        Ok(Self {
            frame,
            encoder,
            width: width as usize,
            row: Vec::new(),
        })
    }

    /// Writes the next rows: whole ones, blue, green, red and an unused byte per pixel.
    pub fn write(&mut self, rows: &[u8]) -> Result<()> {
        debug_assert_eq!(rows.len() % (self.width * 4), 0);
        self.row.clear();
        let colors = rows.as_chunks::<4>().0.iter().flat_map(|pixel| &pixel[..3]);
        self.row.extend(colors);
        let stride = self.width * 3;
        // SAFETY: the buffer has as many rows as said, one after another.
        unsafe {
            self.frame
                .WritePixels((self.row.len() / stride) as u32, stride as u32, &self.row)
        }
        .context("write the picture")
    }

    /// Ends the file, which had all its rows written.
    pub fn finish(self) -> Result<()> {
        const END: &str = "finish the picture file";
        // SAFETY: a plain call on a live interface.
        unsafe { self.frame.Commit() }.context(END)?;
        // SAFETY: as above.
        unsafe { self.encoder.Commit() }.context(END)
    }
}

/// An open PDF file.
#[derive(Debug)]
pub struct Document {
    document: PdfDocument,
    pub pages: u32,
}

impl Document {
    /// Waits for Windows to read the file, so not for the thread of a window.
    pub fn open(path: &str) -> Result<Self> {
        const OPEN: &str = "open the PDF";
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))
            .and_then(|file| file.join())
            .context(OPEN)?;
        let document = PdfDocument::LoadFromFileAsync(&file)
            .and_then(|document| document.join())
            .context(OPEN)?;
        let pages = document.PageCount().context(OPEN)?;
        Ok(Self { document, pages })
    }

    /// The page at `index`, as large as `room` lets it be.
    pub fn page(&self, index: u32, room: (u32, u32)) -> Result<Pixels> {
        const DRAW: &str = "draw a page of the PDF";
        let page = self.document.GetPage(index).context(DRAW)?;
        let size = page.Size().context(DRAW)?;
        let scale = (room.0 as f32 / size.Width.max(1.0)).min(room.1 as f32 / size.Height.max(1.0));
        let side = |length: f32| ((length * scale).round() as u32).clamp(1, MAX_SIDE);
        let options = PdfPageRenderOptions::new().context(DRAW)?;
        options
            .SetDestinationWidth(side(size.Width))
            .context(DRAW)?;
        options
            .SetDestinationHeight(side(size.Height))
            .context(DRAW)?;
        let stream = InMemoryRandomAccessStream::new().context(DRAW)?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)
            .and_then(|drawn| drawn.join())
            .context(DRAW)?;
        // SAFETY: a live stream; the result is asked for as what it is used as.
        let stream: IStream =
            unsafe { CreateStreamOverRandomAccessStream(&stream) }.context(DRAW)?;
        let factory = factory()?;
        // SAFETY: a live stream; any decoder may read it.
        let decoder = unsafe {
            factory.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
        }
        .context(DRAW)?;
        Ok(decode(&factory, &decoder, (MAX_SIDE, MAX_SIDE))?.pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Apartment;

    #[test]
    fn pictures_are_made_smaller_but_not_larger() {
        assert_eq!(fit((4000, 2000), (1000, 1000)), (1000, 500));
        assert_eq!(fit((100, 50), (1000, 1000)), (100, 50));
        assert_eq!(fit((10_000, 1), (1000, 1000)), (1000, 1));
    }

    #[test]
    fn a_picture_written_in_parts_is_read_whole() {
        let _apartment = Apartment::enter().unwrap();
        let path = std::env::temp_dir().join(format!("litebrisk-{}.png", std::process::id()));
        let name = path.to_string_lossy();
        let mut png = Png::create(&name, (32, 24)).unwrap();
        for part in [[200, 40, 20, 0], [20, 40, 200, 0]] {
            png.write(&part.repeat(32 * 12)).unwrap();
        }
        png.finish().unwrap();
        let picture = read(&name, (32, 24));
        std::fs::remove_file(&path).unwrap();
        let data = picture.unwrap().pixels.data;
        assert_eq!(data[..3], [200, 40, 20]);
        assert_eq!(data[data.len() - 4..data.len() - 1], [20, 40, 200]);
    }

    #[test]
    fn a_picture_is_read_to_fit() {
        let _apartment = Apartment::enter().unwrap();
        let icon = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/litebrisk-dock.png"
        );
        let picture = read(
            &std::fs::canonicalize(icon).unwrap().to_string_lossy(),
            (64, 64),
        );
        let picture = picture.unwrap();
        assert_eq!(picture.pixels.width.max(picture.pixels.height), 64);
        assert!(picture.pixels.data.iter().any(|&byte| byte != 0));
        assert!(read(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"), (64, 64)).is_err());
    }
}
