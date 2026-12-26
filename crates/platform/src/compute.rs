//! Computing on the graphics card without getting in anyone's way.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_POINTER, ERROR_TIMEOUT, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_11_0, D3D11_SRV_DIMENSION_BUFFEREX};
use windows::Win32::Graphics::Direct3D11::D3D11_UAV_DIMENSION_BUFFER;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS,
    D3D11_BUFFER_DESC, D3D11_BUFFER_UAV, D3D11_BUFFER_UAV_FLAG_RAW, D3D11_BUFFEREX_SRV,
    D3D11_BUFFEREX_SRV_FLAG_RAW, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_SINGLETHREADED,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DESC,
    D3D11_QUERY_EVENT, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, D3D11_SAMPLER_DESC,
    D3D11_SDK_VERSION, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
    D3D11_UNORDERED_ACCESS_VIEW_DESC, D3D11_UNORDERED_ACCESS_VIEW_DESC_0, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Buffer, ID3D11ComputeShader, ID3D11Device,
    ID3D11DeviceContext, ID3D11Query, ID3D11Resource, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_SNORM, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_TYPELESS,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::Interface;

use crate::error::Context;
use crate::{Error, Result};

const MAKE: &str = "make room on the graphics card";
/// The lowest a program may ask for its work on the card.
const LOWEST: i32 = -7;
/// The card resets a driver that is busy for two seconds; work is given up some time after.
const PATIENCE: Duration = Duration::from_secs(20);

/// What a point of a [`Grid`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// One 32-bit number.
    Number,
    /// Four numbers from -1 to 1 in a byte each.
    Four,
}

impl Cell {
    fn format(self) -> DXGI_FORMAT {
        match self {
            Self::Number => DXGI_FORMAT_R32_FLOAT,
            Self::Four => DXGI_FORMAT_R8G8B8A8_SNORM,
        }
    }

    const BYTES: u32 = 4;
}

/// Something in the card's memory that programs read and write.
#[derive(Debug)]
pub struct Room {
    resource: ID3D11Resource,
    read: ID3D11ShaderResourceView,
    write: ID3D11UnorderedAccessView,
    /// What the processor can read is copied here first.
    copy: Option<ID3D11Resource>,
    /// In bytes, and how many a row has.
    size: usize,
    row: usize,
}

/// A compute shader.
#[derive(Debug)]
pub struct Program(ID3D11ComputeShader);

#[derive(Debug)]
pub struct Card {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    done: ID3D11Query,
    sampler: ID3D11SamplerState,
}

impl Card {
    /// The first graphics card, at the lowest priority. An error when there is none.
    pub fn new() -> Result<Self> {
        const OPEN: &str = "open the graphics card";
        let (mut device, mut context) = (None, None);
        // SAFETY: out pointers to Options the call fills; one feature level.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .context(OPEN)?;
        let device: ID3D11Device = filled(device)?;
        let dxgi: IDXGIDevice = device.cast().context(OPEN)?;
        // SAFETY: a plain call on a live device. Refused, the work is done at the usual priority.
        let _ = unsafe { dxgi.SetGPUThreadPriority(LOWEST) };
        let mut done = None;
        let query = D3D11_QUERY_DESC {
            Query: D3D11_QUERY_EVENT,
            MiscFlags: 0,
        };
        // SAFETY: a valid description and out pointer.
        unsafe { device.CreateQuery(&query, Some(&mut done)) }.context(OPEN)?;
        let sampling = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ..Default::default()
        };
        let mut sampler = None;
        // SAFETY: as above.
        unsafe { device.CreateSamplerState(&sampling, Some(&mut sampler)) }.context(OPEN)?;
        Ok(Self {
            device,
            context: filled(context)?,
            done: filled(done)?,
            sampler: filled(sampler)?,
        })
    }

    /// A program from compiled shader code.
    pub fn program(&self, code: &[u8]) -> Result<Program> {
        let mut shader = None;
        // SAFETY: Windows checks the code, which outlives the call.
        unsafe {
            self.device
                .CreateComputeShader(code, None, Some(&mut shader))
        }
        .context("load the shader")?;
        filled(shader).map(Program)
    }

    /// A square of `side` by `side` points, read smoothly between them. `readable` when the
    /// processor reads it back.
    pub fn grid(&self, side: u32, cell: Cell, readable: bool) -> Result<Room> {
        let shape = D3D11_TEXTURE2D_DESC {
            Width: side,
            Height: side,
            MipLevels: 1,
            ArraySize: 1,
            Format: cell.format(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_UNORDERED_ACCESS.0) as u32,
            ..Default::default()
        };
        let texture = |shape: &D3D11_TEXTURE2D_DESC| {
            let mut texture = None;
            // SAFETY: a valid description and out pointer.
            unsafe { self.device.CreateTexture2D(shape, None, Some(&mut texture)) }
                .context(MAKE)?;
            filled::<ID3D11Texture2D>(texture)?.cast().context(MAKE)
        };
        let resource: ID3D11Resource = texture(&shape)?;
        let copy = readable
            .then(|| {
                texture(&D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..shape
                })
            })
            .transpose()?;
        let row = (side * Cell::BYTES) as usize;
        self.room(resource, copy, row * side as usize, row, (None, None))
    }

    /// `size` plain bytes, a multiple of four.
    pub fn bytes(&self, size: usize, readable: bool) -> Result<Room> {
        let shape = D3D11_BUFFER_DESC {
            ByteWidth: size as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_UNORDERED_ACCESS.0) as u32,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32,
            ..Default::default()
        };
        let resource = self.buffer(&shape, None)?.cast().context(MAKE)?;
        let copy = readable
            .then(|| {
                let shape = D3D11_BUFFER_DESC {
                    ByteWidth: size as u32,
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                };
                self.buffer(&shape, None)?.cast().context(MAKE)
            })
            .transpose()?;
        let words = size as u32 / 4;
        let read = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D11_SRV_DIMENSION_BUFFEREX,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                BufferEx: D3D11_BUFFEREX_SRV {
                    FirstElement: 0,
                    NumElements: words,
                    Flags: D3D11_BUFFEREX_SRV_FLAG_RAW.0 as u32,
                },
            },
        };
        let write = D3D11_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
            Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D11_BUFFER_UAV {
                    FirstElement: 0,
                    NumElements: words,
                    Flags: D3D11_BUFFER_UAV_FLAG_RAW.0 as u32,
                },
            },
        };
        self.room(resource, copy, size, size, (Some(&read), Some(&write)))
    }

    fn room(
        &self,
        resource: ID3D11Resource,
        copy: Option<ID3D11Resource>,
        size: usize,
        row: usize,
        (reading, writing): (
            Option<&D3D11_SHADER_RESOURCE_VIEW_DESC>,
            Option<&D3D11_UNORDERED_ACCESS_VIEW_DESC>,
        ),
    ) -> Result<Room> {
        let (mut read, mut write) = (None, None);
        let reading = reading.map(std::ptr::from_ref);
        // SAFETY: a live resource, a valid description or none, and an out pointer.
        unsafe {
            self.device
                .CreateShaderResourceView(&resource, reading, Some(&mut read))
        }
        .context(MAKE)?;
        let writing = writing.map(std::ptr::from_ref);
        // SAFETY: as above.
        unsafe {
            self.device
                .CreateUnorderedAccessView(&resource, writing, Some(&mut write))
        }
        .context(MAKE)?;
        Ok(Room {
            resource,
            read: filled(read)?,
            write: filled(write)?,
            copy,
            size,
            row,
        })
    }

    fn buffer(&self, shape: &D3D11_BUFFER_DESC, holds: Option<&[u8]>) -> Result<ID3D11Buffer> {
        debug_assert!(holds.is_none_or(|bytes| bytes.len() == shape.ByteWidth as usize));
        let from = holds.map(|bytes| D3D11_SUBRESOURCE_DATA {
            pSysMem: bytes.as_ptr().cast(),
            ..Default::default()
        });
        let mut buffer = None;
        // SAFETY: a valid description and out pointer; what it is filled from, if anything, has
        // the size described.
        unsafe {
            self.device.CreateBuffer(
                shape,
                from.as_ref().map(std::ptr::from_ref),
                Some(&mut buffer),
            )
        }
        .context(MAKE)?;
        filled(buffer)
    }

    /// Fills `room` with `bytes`, which are as many as it holds.
    pub fn fill(&self, room: &Room, bytes: &[u8]) {
        assert_eq!(bytes.len(), room.size, "a room is filled whole");
        // SAFETY: a live resource; the bytes cover all its rows.
        unsafe {
            self.context.UpdateSubresource(
                &room.resource,
                0,
                None,
                bytes.as_ptr().cast(),
                room.row as u32,
                0,
            );
        }
    }

    /// Runs `program` in `groups` across and down, and waits until the card has done it. Returns
    /// how long that took. `numbers` are its constants, each set in a slot of its own.
    pub fn run(
        &self,
        program: &Program,
        numbers: &[&[[f32; 4]]],
        inputs: &[&Room],
        outputs: &[&Room],
        groups: (u32, u32),
    ) -> Result<Duration> {
        let constants = numbers
            .iter()
            .map(|numbers| {
                let bytes: Vec<u8> = numbers
                    .as_flattened()
                    .iter()
                    .flat_map(|n| n.to_ne_bytes())
                    .collect();
                let shape = D3D11_BUFFER_DESC {
                    ByteWidth: bytes.len() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                };
                self.buffer(&shape, Some(&bytes)).map(Some)
            })
            .collect::<Result<Vec<_>>>()?;
        let read: Vec<_> = inputs.iter().map(|room| Some(room.read.clone())).collect();
        let write: Vec<_> = outputs
            .iter()
            .map(|room| Some(room.write.clone()))
            .collect();
        let context = &self.context;
        // SAFETY: a live shader without class instances.
        unsafe { context.CSSetShader(&program.0, None) };
        // SAFETY: live buffers; the slice comes with its length.
        unsafe { context.CSSetConstantBuffers(0, Some(&constants)) };
        // SAFETY: as above, a live sampler.
        unsafe { context.CSSetSamplers(0, Some(&[Some(self.sampler.clone())])) };
        // SAFETY: as above, live views.
        unsafe { context.CSSetShaderResources(0, Some(&read)) };
        // SAFETY: as above; no view has a counter.
        unsafe {
            context.CSSetUnorderedAccessViews(0, write.len() as u32, Some(write.as_ptr()), None);
        }
        let started = Instant::now();
        // SAFETY: everything the program uses is bound.
        unsafe { context.Dispatch(groups.0, groups.1, 1) };
        // Lets go of the views, or a later pass could not read what this one wrote.
        // SAFETY: clears all state of the context.
        unsafe { context.ClearState() };
        self.wait(started)?;
        Ok(started.elapsed())
    }

    fn wait(&self, started: Instant) -> Result<()> {
        const RUN: &str = "compute on the graphics card";
        // SAFETY: a live query, asked about what was given to the card until now.
        unsafe { self.context.End(&self.done) };
        // SAFETY: no arguments.
        unsafe { self.context.Flush() };
        loop {
            let mut done = windows::core::BOOL(0);
            // SAFETY: an event query answers with a BOOL. While it has no answer the call
            // succeeds and leaves the value alone.
            unsafe {
                self.context.GetData(
                    &self.done,
                    Some(std::ptr::from_mut(&mut done).cast()),
                    size_of_val(&done) as u32,
                    0,
                )
            }
            .context(RUN)?;
            if done.as_bool() {
                return Ok(());
            }
            if started.elapsed() > PATIENCE {
                return Err(Error::from_code(RUN, ERROR_TIMEOUT.to_hresult()));
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Hands `take` what `room` holds, row by row. The room was made readable.
    pub fn read(&self, room: &Room, mut take: impl FnMut(&[u8])) -> Result<()> {
        const READ: &str = "read from the graphics card";
        let copy = filled(room.copy.as_ref())?;
        // SAFETY: two live resources of the same shape.
        unsafe { self.context.CopyResource(copy, &room.resource) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a staging resource that may be read, and a valid out pointer.
        unsafe {
            self.context
                .Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .context(READ)?;
        for row in 0..room.size / room.row {
            // SAFETY: mapped memory has all rows, each `RowPitch` after the last.
            let start = unsafe {
                mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize)
            };
            // SAFETY: a row has at least `row` bytes, which nothing writes while it is mapped.
            take(unsafe { std::slice::from_raw_parts(start, room.row) });
        }
        // SAFETY: mapped above; no slice of it is left.
        unsafe { self.context.Unmap(copy, 0) };
        Ok(())
    }
}

/// What a call that succeeded has put there.
fn filled<T>(made: Option<T>) -> Result<T> {
    made.ok_or_else(|| Error::from_code(MAKE, E_POINTER))
}

/// Whole numbers among the constants of a program: their bits, as the shader reads them.
#[must_use]
pub fn whole(number: u32) -> f32 {
    f32::from_bits(number)
}
