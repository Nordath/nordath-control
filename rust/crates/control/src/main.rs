// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use nordath_control::backend::{self, Backend, How};
use nordath_control::core::Core;
use nordath_control::dev;
use nordath_control::hardware::{self, Hardware};
use nordath_control::http::{Http, UreqHttp};
use nordath_control::hub::{self, Hub};
use nordath_control::server::{self, App};
use nordath_control::update_check;
use nordath_control::updates::{self, Updates};
use nordath_control::winapi::{self, Tray, TrayEvent};
use std::sync::Arc;

fn main() {
    winapi::init_dpi();
    // --demo: a made-up machine that changes in memory only, to try the interface without risking a real device
    let demo = std::env::args().any(|a| a == "--demo");
    // --relaunch: started by an update, while the copy that updated is still ending
    let relaunch = std::env::args().any(|a| a == "--relaunch");
    // --background: start in the tray without opening the window
    let background = std::env::args().any(|a| a == "--background");
    if !demo && !dev::allow_second_copy() && winapi::already_running(relaunch) {
        return;
    }
    update_check::clean_up();
    let backend: Arc<dyn Backend> = if demo {
        Arc::new(backend::Demo::new())
    } else {
        Arc::from(backend::system())
    };
    // the fans, the sensors and the lights; the demo's are made up and its choices are not kept
    let hardware: Arc<dyn Hardware> = if demo {
        Arc::new(hardware::Demo::new())
    } else {
        Arc::from(hardware::system())
    };
    let http: Arc<dyn Http> = Arc::new(UreqHttp::new(&format!("NordathControl/{}", nordath_control::VERSION)));
    let hub = Hub::start(hardware.clone(), if demo { dev::demo_store() } else { hub::store_path() });
    if !demo {
        hub.refresh_autostart();
    }
    let updates = if demo {
        let pc = Arc::new(updates::Demo::default());
        Updates::new(Some(pc.clone()), pc)
    } else {
        Updates::new(updates::system(), http.clone())
    };
    let core = Core::new(backend.clone(), http, hardware.clone());
    core.start();

    let quit_hardware = hardware.clone();
    let (restart_hardware, restart_core) = (hardware.clone(), core.clone());
    let app = Arc::new(App {
        hub,
        core: core.clone(),
        updates,
        mcp: {
            // the assistants' key and switch (off until the player turns it on) are kept in Nordath Control's folder; the demo keeps none
            let files = (!demo)
                .then(winapi::ui_file)
                .flatten()
                .map(|p| (p.with_file_name("mcp.on"), p.with_file_name("mcp.key")));
            let key = if demo {
                server::new_token()
            } else {
                winapi::saved_secret("mcp.key", server::new_token)
            };
            nordath_control::mcp::Mcp::open(key, files)
        },
        quit: Box::new(move || {
            // the fans go back to their own curves: nobody is left to watch them
            quit_hardware.restore();
            winapi::quit()
        }),
        restart: Box::new(move || {
            // the new copy first: if it cannot start, nothing was touched
            winapi::spawn_restart()?;
            // the tray icon goes first, or it stays until the mouse passes over it; the fans go back to their own curves for the moment
            restart_core.keep_tray(None);
            restart_hardware.restore();
            std::thread::sleep(std::time::Duration::from_millis(200));
            winapi::quit()
        }),
    });
    // the demo takes any free port, so that it never meets a real Nordath Control
    let (fixed_token, demo_port) = if demo { dev::demo_key() } else { (None, 0) };
    let token = match fixed_token {
        Some(t) => t,
        None if demo => server::new_token(),
        None => winapi::saved_key(server::new_token),
    };
    let port = match server::start(app, token.clone(), if demo { demo_port } else { server::PORT }) {
        Ok(port) => port,
        Err(e) => {
            eprintln!("Nordath Control could not start its interface: {e}");
            return;
        }
    };
    let url = format!("http://{}:{port}/?t={token}", server::HOST);

    let tray_backend = backend.clone();
    let (tray_core, tray_url, tray_hardware) = (core.clone(), url.clone(), hardware.clone());
    let tray = Tray::start(Arc::new(move |event| match event {
        TrayEvent::Open => winapi::show_launcher(&tray_url),
        TrayEvent::CheckUpdates => {
            winapi::show_launcher(&tray_url);
            tray_core.check_for_update(true);
        }
        TrayEvent::UnblockAll => {
            let backend = tray_backend.clone();
            std::thread::spawn(move || {
                for d in backend.list().unwrap_or_default().into_iter().filter(|d| d.blocked) {
                    let _ = backend.set_blocked(&d.instance_id, false, How::Whole);
                }
            });
        }
        TrayEvent::Exit => {
            tray_hardware.restore();
            winapi::quit()
        }
    }));
    core.keep_tray(tray);
    if !demo {
        winapi::publish_ui(&url);
        core.check_for_update(false);
    }
    if demo {
        println!("{url}");
    }
    if !background && !demo {
        winapi::show_launcher(&url);
    }
    // everything runs on threads of its own: this one only has to stay
    loop {
        std::thread::park();
    }
}
