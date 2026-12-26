//! A DirectComposition visual tree for one window, with Direct2D drawing into its surfaces.
//!
//! Content is drawn once into an [`Image`]; motion is a change of a [`Layer`]'s transform, which
//! the compositor applies without the app drawing anything (ADR 0001). Everything made here
//! belongs to one GPU device: when [`Compositor::is_lost`] says it is gone, drop the
//! compositor with all its layers and images and make a new one.

use std::time::Duration;

use windows::Foundation::Numerics::{Matrix3x2, Matrix4x4};
use windows::Win32::Foundation::{HANDLE, HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1Brush, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1RenderTarget,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCOMPOSITION_BORDER_MODE_HARD,
    DCOMPOSITION_BORDER_MODE_SOFT, DCompositionCreateDevice3, IDCompositionDesktopDevice,
    IDCompositionSurface, IDCompositionTarget, IDCompositionVisual2, IDCompositionVisual3,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::Interface;

use crate::Result;
use crate::error::Context;
use crate::shell::Pixels;
use crate::text::Text;
use crate::window::WindowRef;

/// A colour with straight (not premultiplied) alpha, each channel from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

/// A rectangle in pixels with fractional edges.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

/// Scale about the origin, then translate. Enough for every motion the dock makes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub scale_x: f32,
    pub scale_y: f32,
    pub x: f32,
    pub y: f32,
}

impl Transform {
    #[must_use]
    pub fn translate(x: f32, y: f32) -> Self {
        Self {
            scale_x: 1.0,
            scale_y: 1.0,
            x,
            y,
        }
    }

    fn matrix(self) -> Matrix3x2 {
        Matrix3x2 {
            m11: self.scale_x,
            m12: 0.0,
            m21: 0.0,
            m22: self.scale_y,
            m31: self.x,
            m32: self.y,
        }
    }
}

/// A shape with level edges above and below, and sides that need not be upright.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trapezoid {
    pub top: f32,
    pub bottom: f32,
    /// The left and right end of the upper edge, and of the lower one.
    pub upper: (f32, f32),
    pub lower: (f32, f32),
}

impl Trapezoid {
    /// The projection that takes the rectangle `from` to this shape. Both edges keep their
    /// proportions, so shapes that share an edge fit together.
    fn matrix(self, from: RectF) -> Matrix4x4 {
        let length = |(left, right): (f32, f32)| (right - left).max(1.0);
        let across = (from.right - from.left).max(1.0);
        let down = (from.bottom - from.top).max(1.0);
        // How much farther away the lower edge is.
        let far = length(self.upper) / length(self.lower);
        let along = length(self.upper) / across;
        let (x, y, w) = (
            (self.lower.0 * far - self.upper.0) / down,
            (self.bottom * far - self.top) / down,
            (far - 1.0) / down,
        );
        Matrix4x4 {
            m11: along,
            m21: x,
            m22: y,
            m24: w,
            m33: 1.0,
            m41: self.upper.0 - from.left * along - from.top * x,
            m42: self.top - from.top * y,
            m44: 1.0 - from.top * w,
            ..Default::default()
        }
    }
}

/// The GPU device, the window's composition target and the root of its visual tree.
#[derive(Debug)]
pub struct Compositor {
    d3d: ID3D11Device,
    dcomp: IDCompositionDesktopDevice,
    /// The window shows the tree only while this exists.
    target: IDCompositionTarget,
    root: Layer,
}

impl Compositor {
    pub fn new(window: WindowRef) -> Result<Self> {
        // Content is drawn once and moved by the compositor, so the app's own device does
        // almost no work: the software rasterizer is fast enough and keeps the GPU driver
        // (tens of megabytes) out of the process. See docs/budget.md.
        let d3d = create_d3d_device(D3D_DRIVER_TYPE_WARP)
            .or_else(|_| create_d3d_device(D3D_DRIVER_TYPE_HARDWARE))?;
        let dxgi: IDXGIDevice = d3d.cast().context("reach the DXGI device")?;
        // SAFETY: a factory for this thread only; the dock draws on its UI thread.
        let factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .context("create the 2D factory")?;
        // SAFETY: `dxgi` is a live device.
        let d2d: ID2D1Device =
            unsafe { factory.CreateDevice(&dxgi) }.context("create the 2D device")?;
        // A composition device made from the 2D device hands out 2D device contexts from its
        // surfaces' BeginDraw.
        // SAFETY: `d2d` is a live device.
        let dcomp: IDCompositionDesktopDevice =
            unsafe { DCompositionCreateDevice3(&d2d) }.context("create the composition device")?;
        // SAFETY: the window is live and belongs to this thread; topmost puts the tree above
        // any child windows.
        let target = unsafe { dcomp.CreateTargetForHwnd(window.hwnd(), true) }
            .context("attach to the window")?;
        let root = Layer::new(&dcomp, &target)?;
        // Transformed content gets antialiased edges instead of stair steps.
        // SAFETY: plain calls on a live visual.
        unsafe { root.visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT) }
            .context("set the border mode")?;
        // SAFETY: as above.
        unsafe { target.SetRoot(&root.visual) }.context("set the root visual")?;
        Ok(Self {
            d3d,
            dcomp,
            target,
            root,
        })
    }

    #[must_use]
    pub fn root(&self) -> &Layer {
        &self.root
    }

    pub fn create_layer(&self) -> Result<Layer> {
        Layer::new(&self.dcomp, &self.target)
    }

    pub(crate) fn device(&self) -> &IDCompositionDesktopDevice {
        &self.dcomp
    }

    /// Clips `layer` to `rect`, in pixels from its origin, with round corners.
    pub fn clip_round(&self, layer: &Layer, rect: RectF, radius: f32) -> Result<()> {
        const DOING: &str = "round a visual's corners";
        // SAFETY: a plain call on a live device.
        let clip = unsafe { self.dcomp.CreateRectangleClip() }.context(DOING)?;
        // SAFETY: plain values for a live clip.
        unsafe { clip.SetLeft2(rect.left) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetTop2(rect.top) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetRight2(rect.right) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetBottom2(rect.bottom) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetTopLeftRadiusX2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetTopLeftRadiusY2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetTopRightRadiusX2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetTopRightRadiusY2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetBottomLeftRadiusX2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetBottomLeftRadiusY2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetBottomRightRadiusX2(radius) }.context(DOING)?;
        // SAFETY: as above.
        unsafe { clip.SetBottomRightRadiusY2(radius) }.context(DOING)?;
        // SAFETY: the clip belongs to the same device as the visual, which keeps it alive.
        unsafe { layer.visual.SetClip(&clip) }.context(DOING)
    }

    /// A layer around a visual another call made for this device.
    pub(crate) fn layer_of(&self, visual: IDCompositionVisual3) -> Result<Layer> {
        Layer::around(visual, &self.target)
    }

    /// A layer that shows what is drawn into the shared surface behind `handle`, which may be
    /// closed after this.
    pub(crate) fn layer_of_surface(&self, handle: HANDLE) -> Result<Layer> {
        const SHOW: &str = "show a shared surface";
        // SAFETY: a live handle of a composition surface.
        let surface = unsafe { self.dcomp.CreateSurfaceFromHandle(handle) }.context(SHOW)?;
        let layer = self.create_layer()?;
        // SAFETY: the surface was opened by the visual's device.
        unsafe { layer.visual.SetContent(&surface) }.context(SHOW)?;
        Ok(layer)
    }

    /// Makes an image `width` by `height` pixels and draws it with `draw`, starting transparent.
    pub fn create_image(
        &self,
        width: u32,
        height: u32,
        draw: impl FnOnce(&mut Canvas<'_>),
    ) -> Result<Image> {
        let (width, height) = (width.max(1), height.max(1));
        // SAFETY: a plain call on a live device.
        let surface = unsafe {
            self.dcomp.CreateSurface(
                width,
                height,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_ALPHA_MODE_PREMULTIPLIED,
            )
        }
        .context("create a surface")?;
        let mut offset = POINT::default();
        // SAFETY: drawing the whole surface; `offset` receives where it lives in its atlas.
        let context: ID2D1DeviceContext =
            unsafe { surface.BeginDraw(None, &mut offset) }.context("start drawing")?;
        // The context arrives in its drawing state, already targeting the atlas; content is
        // placed at `offset` and drawn in pixels.
        // SAFETY: plain calls on the live context between BeginDraw and EndDraw.
        unsafe {
            context.SetDpi(96.0, 96.0);
        }
        // SAFETY: as above.
        unsafe {
            context.SetTransform(&Transform::translate(offset.x as f32, offset.y as f32).matrix());
        }
        // ClearType needs an opaque background to blend with; the images are transparent.
        // SAFETY: as above.
        unsafe { context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        // SAFETY: as above.
        unsafe { context.Clear(Some(&Color::rgba(0, 0, 0, 0.0).d2d())) };
        let mut canvas = Canvas { context: &context };
        draw(&mut canvas);
        // SAFETY: ends the draw started above; device loss is reported here.
        unsafe { surface.EndDraw() }.context("finish drawing")?;
        Ok(Image {
            surface,
            _target: self.target.clone(),
            width,
            height,
        })
    }

    /// Makes an image of `pixels` scaled into `width` by `height` pixels with a high-quality
    /// filter.
    pub fn image_from_pixels(&self, pixels: &Pixels, width: u32, height: u32) -> Result<Image> {
        let mut failure = None;
        let image = self.create_image(width, height, |canvas| {
            if let Err(error) = canvas.draw_pixels(
                pixels,
                RectF {
                    left: 0.0,
                    top: 0.0,
                    right: width as f32,
                    bottom: height as f32,
                },
            ) {
                failure = Some(error);
            }
        })?;
        match failure {
            Some(error) => Err(error),
            None => Ok(image),
        }
    }

    /// Applies every change made since the last commit, atomically, at the next frame.
    pub fn commit(&self) -> Result<()> {
        // SAFETY: a plain call on a live device.
        unsafe { self.dcomp.Commit() }.context("commit the frame")
    }

    /// When the compositor will show what is committed now, on its own clock, and the time
    /// between two frames, zero when it does not know. Motion stepped by this clock does not
    /// depend on the moment the app wakes up within a frame.
    pub fn next_frame(&self) -> Result<(Duration, Duration)> {
        // SAFETY: a plain query on a live device.
        let frame = unsafe { self.dcomp.GetFrameStatistics() }.context("read the frame clock")?;
        let (at, frequency) = (
            u64::try_from(frame.nextEstimatedFrameTime).unwrap_or(0),
            u64::try_from(frame.timeFrequency).unwrap_or(0).max(1),
        );
        let part = u128::from(at % frequency) * 1_000_000_000 / u128::from(frequency);
        let rate = frame.currentCompositionRate;
        let period = (u64::from(rate.Denominator) * 1_000_000_000)
            .checked_div(u64::from(rate.Numerator))
            .unwrap_or(0);
        Ok((
            Duration::new(at / frequency, part as u32),
            Duration::from_nanos(period),
        ))
    }

    /// Whether the GPU device is gone (driver update, reset, removal).
    #[must_use]
    pub fn is_lost(&self) -> bool {
        // SAFETY: a plain query on a live device.
        unsafe { self.d3d.GetDeviceRemovedReason() }.is_err()
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        // A tree that still shows an image keeps the device and all its memory alive for good,
        // even when nothing refers to either any more.
        let _ = self.root.clear();
    }
}

fn create_d3d_device(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: out pointer to an Option the call fills; BGRA support is what Direct2D needs.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }
    .context("create the GPU device")?;
    device.ok_or_else(|| {
        crate::Error::from_code(
            "create the GPU device",
            windows::Win32::Foundation::E_POINTER,
        )
    })
}

/// A visual: a position in the tree with optional content, a transform and a clip.
#[derive(Debug, Clone)]
pub struct Layer {
    visual: IDCompositionVisual3,
    /// Dropped after the visual: one that outlives the target is never freed, and keeps the
    /// drawing device with all its memory.
    _target: IDCompositionTarget,
}

impl Layer {
    fn new(dcomp: &IDCompositionDesktopDevice, target: &IDCompositionTarget) -> Result<Self> {
        // SAFETY: a plain call on a live device.
        let visual: IDCompositionVisual3 = unsafe { dcomp.CreateVisual() }
            .context("create a visual")?
            .cast()
            .context("create a visual")?;
        Self::around(visual, target)
    }

    fn around(visual: IDCompositionVisual3, target: &IDCompositionTarget) -> Result<Self> {
        // Bilinear filtering for scaled content; nearest neighbour shimmers while icons grow.
        // SAFETY: a plain call on a live visual.
        unsafe { visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR) }
            .context("set the interpolation mode")?;
        Ok(Self {
            visual,
            _target: target.clone(),
        })
    }

    /// Adds `child` on top of this layer's other children.
    pub fn add(&self, child: &Layer) -> Result<()> {
        // With no reference visual, `insertabove = false` puts the child in front of all its
        // siblings; `true` would put it behind them.
        // SAFETY: both visuals belong to the same device; a visual is added to one parent only,
        // which the callers' tree structure guarantees.
        unsafe { self.visual.AddVisual(&child.visual, false, None) }.context("add a visual")
    }

    /// Takes `child`, one of this layer's children, out of it.
    pub fn remove(&self, child: &Layer) -> Result<()> {
        // SAFETY: a plain call on live visuals; one that is not a child is an error.
        unsafe { self.visual.RemoveVisual(&child.visual) }.context("remove a visual")
    }

    /// Takes all children out of this layer.
    pub fn clear(&self) -> Result<()> {
        // SAFETY: a plain call on a live visual; the children are released by the tree and
        // live on only through the `Layer`s that still hold them.
        unsafe { self.visual.RemoveAllVisuals() }.context("remove visuals")
    }

    pub fn set_image(&self, image: Option<&Image>) -> Result<()> {
        match image {
            // SAFETY: the surface belongs to the same device as the visual.
            Some(image) => unsafe { self.visual.SetContent(&image.surface) },
            // SAFETY: null content removes the content.
            None => unsafe { self.visual.SetContent(None::<&windows::core::IUnknown>) },
        }
        .context("set a visual's content")
    }

    pub fn set_transform(&self, transform: Transform) -> Result<()> {
        // The 2D transform of IDCompositionVisual; the newer interface shadows the name with a
        // 3D one.
        let visual: &IDCompositionVisual2 = &self.visual;
        // SAFETY: the matrix is a valid value for the call.
        unsafe { visual.SetTransform2(&transform.matrix()) }.context("move a visual")
    }

    /// Shows the part `from` of the layer as `to`; what is around it goes on in the same way.
    pub fn bend(&self, from: RectF, to: Trapezoid) -> Result<()> {
        // SAFETY: the matrix is a valid value for the call.
        unsafe { self.visual.SetTransform2(&to.matrix(from)) }.context("bend a visual")
    }

    /// Clips the layer to `rect` in its own coordinates, before its transform; `None` removes
    /// the clip.
    pub fn set_clip(&self, rect: Option<RectF>) -> Result<()> {
        match rect {
            // SAFETY: the rectangle is a valid value for the call.
            Some(rect) => unsafe { self.visual.SetClip2(&rect.d2d()) },
            // SAFETY: a null clip object removes the clip.
            None => unsafe {
                self.visual.SetClip(
                    None::<&windows::Win32::Graphics::DirectComposition::IDCompositionClip>,
                )
            },
        }
        .context("clip a visual")
    }

    /// Gives the layer's edges no antialiasing, for content placed on whole pixels that must
    /// meet its neighbours without a seam. Soft edges, inherited from the root, blend each edge
    /// with transparency: two layers meeting edge to edge then let what is behind show through
    /// along the join.
    pub fn set_hard_edges(&self) -> Result<()> {
        // SAFETY: a plain call on a live visual.
        unsafe { self.visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD) }
            .context("set the border mode")
    }

    pub fn set_opacity(&self, opacity: f32) -> Result<()> {
        // SAFETY: a plain call on a live visual.
        unsafe { self.visual.SetOpacity2(opacity.clamp(0.0, 1.0)) }
            .context("set a visual's opacity")
    }
}

/// Pixels drawn once and shown by any number of layers.
#[derive(Debug, Clone)]
pub struct Image {
    surface: IDCompositionSurface,
    /// Dropped after the surface, as in [`Layer`].
    _target: IDCompositionTarget,
    width: u32,
    height: u32,
}

impl Image {
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }
}

/// Drawing calls for [`Compositor::create_image`], in the image's pixels.
#[derive(Debug)]
pub struct Canvas<'a> {
    context: &'a ID2D1DeviceContext,
}

/// A vertical gradient: `top` at the rectangle's top edge, `bottom` at its bottom edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Solid(Color),
    Vertical { top: Color, bottom: Color },
}

impl Canvas<'_> {
    pub fn fill_round_rect(&mut self, rect: RectF, radius: f32, paint: Paint) -> Result<()> {
        let brush = self.brush(rect, paint)?;
        let shape = rounded(rect, radius);
        // SAFETY: plain call on the live context with a brush made by it.
        unsafe { self.context.FillRoundedRectangle(&shape, &brush) };
        Ok(())
    }

    /// Draws with `draw`, keeping only what falls inside `rect`.
    pub fn clipped<T>(&mut self, rect: RectF, draw: impl FnOnce(&mut Self) -> T) -> T {
        // SAFETY: a plain call on the live context; the clip is taken off below.
        unsafe {
            self.context
                .PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let drawn = draw(self);
        // SAFETY: takes off the clip put on above.
        unsafe { self.context.PopAxisAlignedClip() };
        drawn
    }

    /// Strokes the outline centred on the edge of `rect`.
    pub fn stroke_round_rect(
        &mut self,
        rect: RectF,
        radius: f32,
        width: f32,
        paint: Paint,
    ) -> Result<()> {
        let brush = self.brush(rect, paint)?;
        let shape = rounded(rect, radius);
        // SAFETY: as above; no stroke style means a plain solid line.
        unsafe {
            self.context
                .DrawRoundedRectangle(&shape, &brush, width, None)
        };
        Ok(())
    }

    /// Draws `text` with its top-left corner at (`x`, `y`).
    pub fn draw_text(&mut self, text: &Text, x: f32, y: f32, color: Color) -> Result<()> {
        // SAFETY: a plain call on the live context.
        let brush = unsafe { self.context.CreateSolidColorBrush(&color.d2d(), None) }
            .context("create a brush")?;
        // SAFETY: as above, with a layout from a DirectWrite factory and a brush of this
        // context.
        unsafe {
            self.context.DrawTextLayout(
                windows::Foundation::Numerics::Vector2 { x, y },
                &text.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    pub fn draw_pixels(&mut self, pixels: &Pixels, into: RectF) -> Result<()> {
        if pixels.data.len() != pixels.width as usize * pixels.height as usize * 4 {
            return Err(crate::Error::from_code(
                "draw an image",
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };
        // SAFETY: the data holds `height` rows of `width * 4` bytes, checked above; it is copied
        // into the bitmap by the call.
        let bitmap = unsafe {
            self.context.CreateBitmap(
                D2D_SIZE_U {
                    width: pixels.width,
                    height: pixels.height,
                },
                Some(pixels.data.as_ptr().cast()),
                pixels.width * 4,
                &properties,
            )
        }
        .context("upload an image")?;
        // SAFETY: plain call on the live context with a bitmap made by it.
        unsafe {
            self.context.DrawBitmap(
                &bitmap,
                Some(&into.d2d()),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        }
        Ok(())
    }

    fn brush(&self, rect: RectF, paint: Paint) -> Result<ID2D1Brush> {
        match paint {
            Paint::Solid(color) => {
                // SAFETY: plain call on the live context.
                unsafe { self.context.CreateSolidColorBrush(&color.d2d(), None) }
                    .context("create a brush")
                    .and_then(|brush| brush.cast().context("create a brush"))
            }
            Paint::Vertical { top, bottom } => {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: top.d2d(),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: bottom.d2d(),
                    },
                ];
                // The render target's version: two stops in gamma 2.2, as the eye expects.
                let target: &ID2D1RenderTarget = self.context;
                // SAFETY: plain call on the live context.
                let collection = unsafe {
                    target.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )
                }
                .context("create a gradient")?;
                let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: windows::Foundation::Numerics::Vector2 {
                        x: rect.left,
                        y: rect.top,
                    },
                    endPoint: windows::Foundation::Numerics::Vector2 {
                        x: rect.left,
                        y: rect.bottom,
                    },
                };
                // SAFETY: as above.
                unsafe {
                    self.context
                        .CreateLinearGradientBrush(&line, None, &collection)
                }
                .context("create a gradient brush")
                .and_then(|brush| brush.cast().context("create a gradient brush"))
            }
        }
    }
}

fn rounded(rect: RectF, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect.d2d(),
        radiusX: radius,
        radiusY: radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{Event, Handler, Options, Window};

    struct Deaf;

    impl Handler for Deaf {
        fn event(&mut self, _: WindowRef, _: Event) {}
    }

    #[test]
    fn a_rectangle_is_bent_to_its_corners() {
        let from = RectF {
            left: 0.0,
            top: 200.0,
            right: 1000.0,
            bottom: 240.0,
        };
        let to = Trapezoid {
            top: 300.0,
            bottom: 330.0,
            upper: (100.0, 900.0),
            lower: (180.0, 580.0),
        };
        let m = to.matrix(from);
        let at = |x: f32, y: f32| {
            let w = x * m.m14 + y * m.m24 + m.m44;
            (
                (x * m.m11 + y * m.m21 + m.m41) / w,
                (x * m.m12 + y * m.m22 + m.m42) / w,
            )
        };
        for (point, wanted) in [
            ((0.0, 200.0), (100.0, 300.0)),
            ((1000.0, 200.0), (900.0, 300.0)),
            ((0.0, 240.0), (180.0, 330.0)),
            ((1000.0, 240.0), (580.0, 330.0)),
            // The middle of an edge stays in its middle.
            ((500.0, 240.0), (380.0, 330.0)),
        ] {
            let (x, y) = at(point.0, point.1);
            assert!(
                (x - wanted.0).abs() < 0.05 && (y - wanted.1).abs() < 0.05,
                "{x} {y}"
            );
        }
    }

    #[test]
    fn a_dropped_compositor_lets_the_device_go() {
        let options = Options {
            class: "LitebriskComposeTest",
            title: "",
            topmost: false,
            tool: true,
            no_activate: true,
            composited: true,
            click_through: false,
        };
        let mut made = None;
        let window = Window::create(options, |window| {
            made = Some(Compositor::new(window)?);
            Ok(Deaf)
        })
        .unwrap();
        let compositor = made.unwrap();
        let device = compositor.d3d.clone();
        let layers = [(); 2].map(|()| compositor.create_layer().unwrap());
        compositor.root().add(&layers[0]).unwrap();
        layers[0].add(&layers[1]).unwrap();
        let image = compositor.create_image(8, 8, |_| {}).unwrap();
        layers[1].set_image(Some(&image)).unwrap();
        compositor.commit().unwrap();
        // The compositor first, as when it is a field before the layers.
        drop((compositor, layers, image, window));

        let raw = device.into_raw();
        // SAFETY: a COM object starts with a pointer to its table.
        let table = unsafe { *raw.cast::<*const windows::core::IUnknown_Vtbl>() };
        // SAFETY: the table of a live object.
        let release = unsafe { (*table).Release };
        // SAFETY: gives up the one reference `device` had.
        let left = unsafe { release(raw) };
        assert_eq!(left, 0, "something still holds the device");
    }
}
