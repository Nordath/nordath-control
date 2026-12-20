// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The wizard in a real window of its own: a native Windows window (title, taskbar icon, dark title bar) around the page, drawn by WebView2, the
//! runtime Windows 10 and 11 include. The page is the same one the browser fallback shows.

use std::convert::Infallible;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, Theme, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

/// The window's icon, from the tool's PNG (8-bit RGBA). A PNG in another format gives no icon rather than no window.
fn icon(png_bytes: &[u8]) -> Option<Icon> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Icon::from_rgba(buf, info.width, info.height).ok()
}

/// Shows `url` in a native window until it is closed or `quit` says so, then ends the process. Returns only when the window could not be made
/// (no WebView2, no display): the caller then falls back to a browser window.
pub fn run(
    title: &str,
    url: &str,
    png_bytes: &[u8],
    width: f64,
    height: f64,
    quit: impl Fn() -> bool + 'static,
) -> Result<Infallible, String> {
    let event_loop = EventLoopBuilder::new().build();
    let mut window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(width, height))
        .with_resizable(false)
        .with_maximizable(false)
        .with_theme(Some(Theme::Dark))
        .with_window_icon(icon(png_bytes));
    if let Some(monitor) = event_loop.primary_monitor() {
        let (m, scale) = (monitor.size(), monitor.scale_factor());
        let (w, h) = ((width * scale) as i32, (height * scale) as i32);
        window = window.with_position(PhysicalPosition::new(
            ((m.width as i32 - w) / 2).max(0),
            ((m.height as i32 - h) / 3).max(0),
        ));
    }
    let window = window.build(&event_loop).map_err(|e| e.to_string())?;
    // WebView2 keeps its profile in a folder; by default that is next to the exe (in Downloads, for a setup). Put it in a temporary one.
    let data = std::env::temp_dir().join(format!("nordath-setup-webview-{}", std::process::id()));
    let mut context = WebContext::new(Some(data.clone()));
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .with_background_color((19, 19, 18, 255))
        .build(&window)
        .map_err(|e| e.to_string())?;
    let mut webview = Some(webview);
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(250));
        let closed = matches!(
            event,
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
        );
        if closed || quit() {
            webview.take();
            let _ = std::fs::remove_dir_all(&data);
            *flow = ControlFlow::Exit;
        }
    })
}
