//! Debug builds only: run `clash-settings --capture` in an empty output
//! directory. Exercise the real renderer without a Client, network or device.
use super::{ui::Item, view, Key, Lang, Ray, Reply, State, Ui};
use clash::{Group, Preview};

pub fn run() -> Result<(), &'static str> {
    let mut r = Ray::open(true)?;
    for (lang, code) in [(Lang::Zh, "zh"), (Lang::En, "en")] {
        let mut u = Ui::new(lang, false, false);
        let draw = |r: &mut Ray, u: &Ui, page: &str| -> Result<(), &'static str> {
            view::draw(r, u, 950, false)?;
            r.capture(&format!("{code}-{page}.png"))?;
            r.end();
            Ok(())
        };
        let reply = |state, preview| Reply {
            state,
            preview,
            manual: None,
            error: None,
        };
        u.next_command(0);
        u.receive(reply(State::default(), None), 0);
        draw(&mut r, &u, "home")?;
        u.key(Key::Ok, 1);
        u.ip = "2001:db8:1:2:3:4:5:6".parse().ok();
        u.next_command(2);
        u.receive(
            reply(
                State::default(),
                Some(Preview {
                    validated: true,
                    port: 7890,
                    adjustments: vec!["allow-lan".into(), "mixed-port".into()],
                    ..Preview::default()
                }),
            ),
            5,
        );
        u.power(true, true, 200);
        draw(&mut r, &u, "file")?;
        u.power(false, true, 960);
        u.key(Key::Ok, 10);
        u.next_command(11);
        u.receive(
            reply(
                State::default(),
                Some(Preview {
                    domains: vec!["rules.example.org".into(), "provider.example.org".into()],
                    ..Preview::default()
                }),
            ),
            12,
        );
        u.key(Key::Down, 13);
        u.key(Key::Down, 14);
        u.key(Key::Ok, 15);
        draw(&mut r, &u, "dependencies")?;
        u.key(Key::Back, 16);
        u.key(Key::X, 17);
        while let Some(action) = u.next_command(18) {
            if matches!(action, clash::Action::Read) {
                u.receive(
                    Reply {
                        error: Some(clash::Error::Permissions),
                        ..reply(State::default(), None)
                    },
                    19,
                );
                break;
            }
            u.receive(reply(State::default(), None), 19);
        }
        u.ip = "192.0.2.36".parse().ok();
        draw(&mut r, &u, "permissions")?;
        u.key(Key::Back, 3);
        u.key(Key::Down, 4);
        u.key(Key::Ok, 5);
        u.key(Key::Down, 6);
        for _ in 0..3 {
            u.key(Key::Ok, 7);
        }
        draw(&mut r, &u, "manual")?;
        for _ in 0..4 {
            u.key(Key::Down, 8);
        }
        u.key(Key::Ok, 9);
        draw(&mut r, &u, "editor")?;
        u.key(Key::Back, 10);
        u.scroll(1., 11);
        draw(&mut r, &u, "fields")?;
        let mut active = Ui::new(lang, false, false);
        active.next_command(0);
        let state = State {
            mode: "rule".into(),
            saved: true,
            running: true,
            port: 7890,
            groups: vec![Group {
                name: "节点选择".into(),
                selected: "Example server · A very long server name for the list".into(),
                selectable: true,
                ..Group::default()
            }],
            ..State::default()
        };
        active.receive(reply(state, None), 1);
        if active.rows.contains(&Item::Tun) {
            active.key(Key::Down, 2);
        }
        draw(&mut r, &active, "active")?;
    }
    Ok(())
}
