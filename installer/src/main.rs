// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! `nordath-setup [--silent] [--dir <folder>] [--no-shortcut] [--no-open] [--manifest <url>] [--port <n>]`

use nordath_setup::http::UreqHttp;
use nordath_setup::install::{self, Progress, Source};
use nordath_setup::product::Product;
use nordath_setup::server::{self, App};
use nordath_setup::window;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Args {
    silent: bool,
    dir: Option<PathBuf>,
    shortcut: bool,
    open: bool,
    manifest: Option<String>,
    port: u16,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        silent: false,
        dir: None,
        shortcut: true,
        open: true,
        manifest: None,
        port: 0,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--silent" => a.silent = true,
            "--no-shortcut" => a.shortcut = false,
            "--no-open" => a.open = false,
            "--dir" => a.dir = Some(PathBuf::from(value("--dir")?)),
            "--manifest" => a.manifest = Some(value("--manifest")?),
            "--port" => a.port = value("--port")?.parse().map_err(|_| "--port needs a number".to_string())?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

fn main() {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("nordath-setup: {e}");
            std::process::exit(2);
        }
    };
    let product = Product::embedded();
    // `--manifest` (a test or a mirror) is trusted for its own downloads; the real run only trusts the product's address.
    let source = match &args.manifest {
        Some(url) => Source {
            manifest_url: Some(url.clone()),
            trusted_prefix: Some(url.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default()),
        },
        None => Source::default(),
    };
    let http = UreqHttp::new(&format!("Nordath-Setup/{} ({})", env!("CARGO_PKG_VERSION"), product.id));

    if args.silent {
        let dir = args.dir.unwrap_or_else(|| install::default_dir(&product));
        let progress = Mutex::new(Progress::default());
        match install::run(&http, &product, &source, &dir, args.shortcut, &progress) {
            Ok(path) => println!(
                "installed {} {} to {}",
                product.name,
                progress.lock().unwrap().version,
                path.display()
            ),
            Err(e) => {
                eprintln!("nordath-setup: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let listener = TcpListener::bind(("127.0.0.1", args.port)).expect("could not listen on the local address");
    let port = listener.local_addr().unwrap().port();
    let app = Arc::new(App {
        product,
        source,
        http: Box::new(http),
        token: server::new_token(),
        port,
        progress: Mutex::new(Progress::default()),
        last_ping: Mutex::new(None),
        quit: AtomicBool::new(false),
        busy: AtomicBool::new(false),
    });
    let url = format!("http://127.0.0.1:{port}/?t={}", app.token);
    {
        let app = Arc::clone(&app);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let app = Arc::clone(&app);
                std::thread::spawn(move || server::handle(&app, stream));
            }
        });
    }
    #[cfg(windows)]
    if args.open {
        let quit_app = Arc::clone(&app);
        let title = format!("Set up {}", app.product.name);
        // Only returns when the native window could not be made; otherwise the process ends with the window.
        let Err(e) = nordath_setup::native::run(&title, &url, nordath_setup::product::ICON, 700.0, 520.0, move || {
            quit_app.quit.load(Ordering::SeqCst)
        });
        eprintln!("nordath-setup: no native window ({e}), using a browser window");
    }
    let mut window = None;
    if args.open {
        window = window::open(&url, 700, 520);
        if window.is_none() {
            eprintln!("nordath-setup: no Edge or Chrome found; open {url} in a browser");
        }
    } else {
        println!("{url}");
    }
    let started = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        if app.quit.load(Ordering::SeqCst) {
            break;
        }
        if app.busy.load(Ordering::SeqCst) {
            continue;
        }
        match *app.last_ping.lock().unwrap() {
            // the window was closed: the page stopped pinging
            Some(t) if t.elapsed() > Duration::from_secs(15) => break,
            None if args.open && started.elapsed() > Duration::from_secs(60) => break,
            _ => {}
        }
    }
    if let Some(mut w) = window {
        let _ = w.kill();
    }
}
