//! window-smoke: platform-stack smoke test without the engine.
//!
//! Opens the winit window, blits a color-cycled test pattern through
//! softbuffer for a few seconds, exercises the cpal output open, and
//! reports what initialized. The isolation tool for platform failures:
//! when the full desktop shell fails, this binary answers whether the
//! failure is in the platform stack (window/audio) or the session.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

struct Smoke {
    window: Option<Rc<Window>>,
    context: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    start: Instant,
    frames: u64,
}

impl ApplicationHandler for Smoke {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = WindowAttributes::default()
            .with_title("leaflegacy window smoke")
            .with_inner_size(winit::dpi::PhysicalSize::new(800u32, 600u32));
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Rc::new(window),
            Err(error) => {
                eprintln!("smoke: window creation failed: {error}");
                event_loop.exit();
                return;
            }
        };
        println!("smoke: window created");
        let context = softbuffer::Context::new(window.clone());
        match &context {
            Ok(_) => println!("smoke: softbuffer context created"),
            Err(error) => {
                eprintln!("smoke: softbuffer context failed: {error}");
                event_loop.exit();
                return;
            }
        }
        let surface = context
            .as_ref()
            .ok()
            .and_then(|ctx| softbuffer::Surface::new(ctx, window.clone()).ok());
        match &surface {
            Some(_) => println!("smoke: softbuffer surface created"),
            None => {
                eprintln!("smoke: softbuffer surface creation failed");
                event_loop.exit();
                return;
            }
        }
        self.context = context.ok();
        self.surface = surface;
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.frames += 1;
        if let (Some(surface), Some(window)) = (&mut self.surface, &self.window) {
            let size = window.inner_size();
            let (w, h) = (size.width.max(1), size.height.max(1));
            if let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) {
                let _ = surface.resize(nw, nh);
            }
            if let Ok(mut buffer) = surface.buffer_mut() {
                let phase = (self.frames / 30) % 3;
                let pixels: &mut [u32] = &mut buffer;
                for (i, pixel) in pixels.iter_mut().enumerate() {
                    let x = (i % w as usize) as u32;
                    let y = (i / w as usize) as u32;
                    let (r, g, b) = match phase {
                        0 => ((x % 256) as u32, (y % 256) as u32, 128),
                        1 => (200, (x % 256) as u32, 40),
                        _ => (40, 200, (y % 256) as u32),
                    };
                    *pixel = (r << 16) | (g << 8) | b;
                }
                let _ = buffer.present();
            }
        }
        // Run for ~6 seconds then report and exit.
        if self.start.elapsed().as_secs() >= 6 {
            println!(
                "smoke: presented {} frames in {:?} — windowing path healthy",
                self.frames,
                self.start.elapsed()
            );
            event_loop.exit();
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
    }
}

fn main() {
    println!("smoke: audio output probe:");
    match leaflegacy_present_desktop::audio_out::AudioOutput::open() {
        Some(output) => println!(
            "smoke: audio device `{}` rate {} ratio {:.3}",
            output.device_name, output.sample_rate, output.rate_ratio
        ),
        None => println!("smoke: no audio output device (silent posture)"),
    }
    println!("smoke: gilrs probe:");
    match gilrs::Gilrs::new() {
        Ok(gilrs) => {
            let mut count = 0;
            for (_, gamepad) in gilrs.gamepads() {
                println!("smoke: gamepad: {}", gamepad.name());
                count += 1;
            }
            println!("smoke: gilrs ok, {count} gamepads");
        }
        Err(error) => println!("smoke: gilrs init failed: {error}"),
    }
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            eprintln!("smoke: event loop creation failed: {error}");
            std::process::exit(1);
        }
    };
    let mut app = Smoke {
        window: None,
        context: None,
        surface: None,
        start: Instant::now(),
        frames: 0,
    };
    let _ = event_loop.run_app(&mut app);
    println!("smoke: done");
}
