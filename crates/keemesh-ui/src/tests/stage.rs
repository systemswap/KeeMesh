//! A window without a screen: it is drawn into memory, and its time only goes
//! on when a test says so.
//!
//! Slint keeps its state for each thread, and every test runs in a thread of
//! its own, so each one has its own window.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use slint::{
    Color, PhysicalSize, Rgba8Pixel, SharedPixelBuffer, Window,
    platform::{
        Platform, PlatformError, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType},
    },
};

#[derive(Default)]
struct Shared {
    window: RefCell<Option<Rc<MinimalSoftwareWindow>>>,
    /// The time that animations and timers see.
    clock: Cell<Duration>,
}

struct Headless(Rc<Shared>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.0.window.replace(Some(window.clone()));
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        self.0.clock.get()
    }
}

/// The place where a window is shown.
pub(super) struct Stage(Rc<Shared>);

impl Stage {
    /// Before the first window of the thread.
    pub(super) fn new() -> Self {
        let shared = Rc::new(Shared::default());
        let platform = Headless(Rc::clone(&shared));
        slint::platform::set_platform(Box::new(platform)).expect("the thread has no window yet");
        Self(shared)
    }

    /// Makes another window, which is not shown on this stage.
    pub(super) fn apart<T>(&self, make: impl FnOnce() -> T) -> T {
        let shown = self.0.window.borrow().clone();
        let made = make();
        self.0.window.replace(shown);
        made
    }

    pub(super) fn resize(&self, window: &Window, (width, height): (u32, u32), scale: f32) {
        window.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let scaled = |length: u32| (length as f32 * scale).round() as u32;
        window.set_size(PhysicalSize::new(scaled(width), scaled(height)));
        self.advance(Duration::from_millis(1));
    }

    /// Lets the time pass for animations and timers.
    pub(super) fn advance(&self, time: Duration) {
        self.0.clock.set(self.0.clock.get() + time);
        slint::platform::update_timers_and_animations();
    }

    /// Draws the whole window. Returns the pixels and how long it took.
    pub(super) fn draw(&self) -> (SharedPixelBuffer<Rgba8Pixel>, Duration) {
        let window = self.0.window.borrow().clone().expect("there is a window");
        let size = window.size();
        let width = usize::try_from(size.width).unwrap();
        let count = width * usize::try_from(size.height).unwrap();
        let mut frame = vec![PremultipliedRgbaColor::default(); count];
        window.request_redraw();
        let start = Instant::now();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut frame, width);
        });
        let took = start.elapsed();
        let mut image = SharedPixelBuffer::<Rgba8Pixel>::new(size.width, size.height);
        // The background of the window covers everything, so no colour has to
        // be divided by its transparency.
        for (target, source) in image.make_mut_slice().iter_mut().zip(&frame) {
            *target = Rgba8Pixel::new(source.red, source.green, source.blue, u8::MAX);
        }
        (image, took)
    }

    /// The colours of these places, in physical pixels.
    pub(super) fn colors_at(&self, places: &[(f32, f32)]) -> Vec<Color> {
        let (image, _) = self.draw();
        let (width, pixels) = (image.width(), image.as_slice());
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let color = |&(x, y): &(f32, f32)| {
            let place = y as usize * width as usize + x as usize;
            let pixel = pixels[place];
            Color::from_rgb_u8(pixel.r, pixel.g, pixel.b)
        };
        places.iter().map(color).collect()
    }

    /// Writes a picture of the window into a file.
    pub(super) fn save_picture(&self, path: &Path) {
        // Twice, because the first drawing can still change sizes.
        self.draw();
        self.advance(Duration::from_millis(1));
        let (image, _) = self.draw();
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, image.width(), image.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(image.as_bytes()).unwrap();
    }
}
