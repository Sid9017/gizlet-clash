//! Full-screen service settings. No kernel or IPC calls on the render thread.
#[cfg(debug_assertions)]
mod capture;
mod form;
mod input;
mod labels;
mod ray;
#[cfg(test)]
mod tests;
mod ui;
mod view;

use clash::{
    client::{self, Client},
    Action, Reply, State,
};
use input::Input;
use ray::Ray;
use std::{env, sync::mpsc, thread, time::Instant};
use ui::{Key, Lang, Page, Ui};

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("Clash: {reason}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), &'static str> {
    #[cfg(debug_assertions)]
    if env::args_os().nth(1).as_deref() == Some("--capture".as_ref()) {
        return capture::run();
    }
    let mut display = Ray::open(false)?;
    let flag = |name: &str| env::var(name).is_ok_and(|v| v == "1");
    let lang = if env::var("GIZLET_LANG").is_ok_and(|v| v.starts_with("zh")) {
        Lang::Zh
    } else {
        Lang::En
    };
    let mut ui = Ui::new(lang, flag("GIZLET_SWAP_AB"), flag("GIZLET_REDUCE_MOTION"));
    let mut input = Input::default();
    let (send, requests) = mpsc::channel::<Action>();
    let (responses, recv) = mpsc::channel();
    let worker = thread::spawn(move || {
        let mut client = Client::new();
        for action in requests {
            let result = match &mut client {
                Ok(c) => c.execute(action),
                Err(e) => Reply {
                    state: State::default(),
                    preview: None,
                    manual: None,
                    error: Some(*e),
                },
            };
            if responses.send(result).is_err() {
                break;
            }
        }
    });
    let (refresh, get_ip) = mpsc::sync_channel(1);
    let (ips, addresses) = mpsc::channel();
    thread::spawn(move || {
        for () in get_ip {
            if ips.send(client::lan_ip()).is_err() {
                break;
            }
        }
    });
    let start = Instant::now();
    let mut ip_due = 0;
    while !display.closed() && !ui.exit {
        let now = start.elapsed().as_millis() as u64;
        display.resize();
        match recv.try_recv() {
            Ok(reply) => ui.receive(reply, now),
            Err(mpsc::TryRecvError::Disconnected) => return Err("Settings worker stopped"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let dragging = input.update(&display, &mut ui, now);
        if let Some(action) = ui.next_command(now) {
            send.send(action).map_err(|_| "Settings worker stopped")?;
        }
        if ui.page == Page::File && display.focused() {
            if let Ok(ip) = addresses.try_recv() {
                ui.ip = ip;
            }
            if now >= ip_due {
                let _ = refresh.try_send(());
                ip_due = now + 2000;
            }
        } else {
            ui.ip = None;
            let _ = addresses.try_recv();
            ip_due = 0;
        }
        view::draw(&mut display, &ui, now, dragging)?;
        display.end();
    }
    drop(display);
    drop(send);
    // Let Client::drop release any unapplied snapshot without stopping the service.
    worker.join().map_err(|_| "Settings worker stopped")
}
