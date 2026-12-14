use super::{
    form::{Edit, Editor, Field, Form},
    input::keyboard,
    ui::{Item, Key::*, Lang, Page, Ui},
};
use clash::{Action, Error, Group, Manual, Preview, Protocol, Reply, State};

fn response(state: State) -> Reply {
    Reply {
        state,
        preview: None,
        manual: None,
        error: None,
    }
}
fn saved(running: bool) -> State {
    State {
        saved: true,
        running,
        mode: "rule".into(),
        port: 7890,
        digest: "current".into(),
        ..State::default()
    }
}
fn candidate() -> Preview {
    Preview {
        digest: "new".into(),
        validated: true,
        port: 7890,
        ..Preview::default()
    }
}
fn start(reply: Reply) -> Ui {
    let mut ui = Ui::new(Lang::Zh, false, false);
    assert!(matches!(ui.next_command(0), Some(Action::Status)));
    ui.receive(reply, 1);
    ui
}
fn ready_file(state: State) -> Ui {
    let mut u = start(response(state.clone()));
    u.key(X, 2);
    assert!(matches!(u.next_command(3), Some(Action::Read)));
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(state)
        },
        4,
    );
    u
}
fn hold(u: &mut Ui, at: u64) -> Option<Action> {
    u.power(false, true, at);
    u.power(true, true, at + 1);
    u.power(true, true, at + 1001);
    u.next_command(at + 1001)
}
fn select(u: &mut Ui, item: Item) {
    for _ in 0..u.rows.len() {
        if u.rows[u.selected] == item {
            return;
        }
        u.key(Down, 10);
    }
    panic!("unreachable item {item:?}");
}

#[test]
fn first_use_and_bidirectional_wrap() {
    let mut u = start(response(State::default()));
    assert_eq!(u.rows, [Item::File, Item::Manual]);
    assert!(!u.can_power());
    for dir in [Left, Right, Up, Down] {
        let before = u.selected;
        u.key(dir, 10);
        assert_ne!(before, u.selected);
    }
    u.key(Ok, 11);
    assert_eq!(u.page, Page::File);
    assert!(matches!(u.next_command(12), Some(Action::Read)));
    u.key(Back, 13);
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(State::default())
        },
        20,
    );
    assert_eq!(u.page, Page::Home);
    assert!(!u.can_power());
    assert!(matches!(u.next_command(21), Some(Action::Discard)));
    u.key(Back, 22);
    assert!(u.exit);
}

#[test]
fn continuous_reads_skip_stale_results_and_fade_in_place() {
    let mut u = ready_file(State::default());
    u.key(Ok, 10);
    assert!(!u.can_power());
    assert!(matches!(u.next_command(11), Some(Action::Read)));
    for _ in 0..6 {
        u.key(Ok, 12);
    }
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(State::default())
        },
        20,
    );
    assert!(!u.can_power());
    assert!(u.flash.is_none());
    assert!(matches!(u.next_command(21), Some(Action::Read)));
    u.receive(
        Reply {
            error: Some(Error::Invalid),
            ..response(State::default())
        },
        30,
    );
    assert!(u.error.is_none());
    assert_eq!(u.row_label(Item::Reload, false, 110).2, 0.5);
    assert_eq!(u.row_label(Item::Reload, false, 200).1, "格式错误");
    assert_eq!(u.row_label(Item::Reload, false, 1430).2, 0.5);
    assert!(u.row_label(Item::Reload, false, 1630).1.is_empty());
    assert!(u.next_command(1700).is_none());
}

#[test]
fn domains_require_explicit_confirmation_before_apply() {
    let mut u = start(response(State::default()));
    u.key(Ok, 2);
    u.next_command(3);
    let domain = "a-very-long-provider-name-with-a-meaningful-suffix.example.org";
    let p = Preview {
        validated: false,
        domains: vec![domain.into()],
        ..candidate()
    };
    u.receive(
        Reply {
            preview: Some(p),
            ..response(State::default())
        },
        4,
    );
    assert!(!u.can_power());
    let shown: String = u
        .rows
        .iter()
        .filter(|r| matches!(r, Item::Domain(..)))
        .map(|&r| u.row_label(r, false, 5).1)
        .collect();
    assert_eq!(shown, domain);
    select(&mut u, Item::Download);
    u.key(Ok, 8);
    assert!(u.confirm && u.next_command(9).is_none());
    u.key(Back, 10);
    assert!(!u.confirm && u.page == Page::File);
    u.key(Ok, 11);
    u.key(Ok, 12);
    assert!(matches!(
        u.next_command(13),
        Some(Action::ConfirmDependencies)
    ));
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(State::default())
        },
        14,
    );
    assert!(matches!(hold(&mut u, 15), Some(Action::Apply)));
    u.receive(response(saved(true)), 1020);
    assert_eq!(u.page, Page::Home);
    assert_eq!(u.selected, 0);
}

#[test]
fn a_conflict_on_start_reloads_the_source_before_editing_the_port() {
    let mut u = start(response(saved(false)));
    assert!(matches!(hold(&mut u, 10), Some(Action::Start)));
    u.receive(
        Reply {
            error: Some(Error::Conflict),
            ..response(saved(false))
        },
        1100,
    );
    assert_eq!(u.rows[u.selected], Item::Port);
    u.key(Ok, 1101);
    assert_eq!(u.page, Page::File);
    assert!(matches!(u.next_command(1102), Some(Action::Read)));
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(saved(false))
        },
        1103,
    );
    assert_eq!(u.rows[u.selected], Item::Port);
    assert!(u.editor.is_none());
    u.key(Ok, 1104);
    assert_eq!(u.editor.as_ref().unwrap().field, Field::LocalPort);
}

#[test]
fn inserting_a_switch_above_reload_does_not_interrupt_stop() {
    let mut u = start(response(saved(true)));
    u.key(X, 10);
    assert!(matches!(u.next_command(11), Some(Action::Read)));
    u.power(true, true, 12);
    let highlight = u.highlight;
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(saved(true))
        },
        400,
    );
    assert_eq!(u.rows[u.selected], Item::Reload);
    assert_eq!(u.highlight, highlight);
    u.power(true, true, 1012);
    assert!(matches!(u.next_command(1012), Some(Action::Stop)));
}

#[test]
fn hold_requires_a_full_second_and_a_release_between_actions() {
    let mut u = start(response(saved(false)));
    u.power(true, true, 10);
    u.power(true, true, 1009);
    assert!(u.next_command(1009).is_none());
    u.power(true, true, 1010);
    assert!(matches!(u.next_command(1010), Some(Action::Start)));
    assert!(u.locked());
    u.key(X, 1011);
    assert_eq!(u.page, Page::Home);
    u.receive(response(saved(true)), 1020);
    u.power(true, true, 3000);
    assert!(u.next_command(3000).is_none());
    assert!(matches!(hold(&mut u, 3001), Some(Action::Stop)));
    u.receive(
        Reply {
            error: Some(Error::Timeout),
            ..response(State::default())
        },
        4100,
    );
    assert!(u.state.running);
    assert!(matches!(hold(&mut u, 4102), Some(Action::Stop)));
}

#[test]
fn blur_release_and_navigation_reset_the_hold_latch() {
    let mut u = start(response(saved(false)));
    u.power(true, true, 10);
    u.power(false, true, 880);
    u.power(true, true, 900);
    u.power(true, false, 999);
    u.power(true, true, 1999);
    assert!(u.progress(1999).is_none());
    assert!(u.next_command(1999).is_none());
    u.power(false, true, 2001);
    u.power(true, true, 2002);
    u.key(X, 2003);
    u.power(true, true, 3004);
    assert!(u.progress(3004).is_none());
    assert!(matches!(u.next_command(3004), Some(Action::Read)));
}

#[test]
fn polling_is_never_an_interaction_lock() {
    let mut u = ready_file(saved(true));
    let flash = u.flash;
    let highlight = u.highlight;
    assert!(matches!(u.next_command(2200), Some(Action::Status)));
    assert!(!u.locked());
    u.power(true, true, 2201);
    u.receive(response(saved(true)), 2701);
    assert_eq!(u.progress(2701), Some(0.5));
    assert_eq!(flash, u.flash);
    assert_eq!(highlight, u.highlight);
    assert!(u.ready());
    u.power(true, true, 3201);
    assert!(matches!(u.next_command(3201), Some(Action::Stop)));
    u.receive(response(saved(false)), 3300);
    assert_eq!(u.page, Page::File);
    assert!(matches!(hold(&mut u, 3301), Some(Action::Apply)));
}

#[test]
fn switch_is_independent_of_the_running_y_action() {
    let mut u = ready_file(saved(true));
    select(&mut u, Item::Switch);
    u.key(Ok, 11);
    assert!(matches!(u.next_command(12), Some(Action::Apply)));
    u.receive(
        Reply {
            error: Some(Error::Conflict),
            preview: Some(candidate()),
            ..response(saved(true))
        },
        13,
    );
    assert_eq!(u.rows[u.selected], Item::Port);
    u.key(Ok, 14);
    assert_eq!(u.editor.as_ref().unwrap().field, Field::LocalPort);
    u.key(Done, 15);
    assert!(matches!(u.next_command(16), Some(Action::Port(7892))));
    assert_eq!(u.state.port, 7890);
}

#[test]
fn no_stale_confirmation_for_tun_clear_or_restore() {
    let mut u = start(response(State {
        previous: true,
        ..saved(true)
    }));
    select(&mut u, Item::Tun);
    u.key(Ok, 10);
    assert!(!u.confirm && u.next_command(11).is_none());
    u.state.tun_available = true;
    u.key(Ok, 12);
    assert!(u.confirm);
    u.key(Right, 13);
    assert!(!u.confirm);
    select(&mut u, Item::Restore);
    u.key(Ok, 14);
    u.key(Back, 15);
    assert!(!u.exit && !u.confirm);
    select(&mut u, Item::Clear);
    u.key(Ok, 16);
    assert!(u.next_command(16).is_none());
    u.key(Ok, 17);
    assert!(matches!(u.next_command(17), Some(Action::Clear)));
    u.receive(response(State::default()), 20);
    assert_eq!(u.rows, [Item::File, Item::Manual]);
}

#[test]
fn selectors_only_cycle_supplied_members() {
    let group = |selectable, choices: Vec<String>| Group {
        name: "Example".into(),
        selected: "one".into(),
        choices,
        selectable,
    };
    let groups = vec![
        group(false, vec!["one".into(), "two".into()]),
        group(true, vec!["one".into()]),
        group(true, vec!["one".into(), "two".into()]),
    ];
    let mut u = start(response(State {
        groups,
        ..saved(true)
    }));
    for i in 0..3 {
        select(&mut u, Item::Group(i));
        u.key(Ok, 10);
        if i != 2 {
            assert!(u.next_command(11).is_none());
        }
    }
    assert!(
        matches!(u.next_command(12),Some(Action::Select{group,node}) if group=="Example" && node=="two")
    );
}

#[test]
fn scp_uses_only_the_file_page_and_brackets_ipv6() {
    let mut u = start(response(State::default()));
    u.ip = "192.0.2.1".parse().ok();
    assert!(u.scp().is_none());
    u.key(X, 2);
    assert!(u.scp().is_none());
    u.ip = "2001:db8::7".parse().ok();
    assert_eq!(u.scp().unwrap(),"scp config.yaml root@[2001:db8::7]:/run/gizlet/profile/services/io.github.sid9017.gizlet-clash/config.yaml");
    u.key(Back, 3);
    u.key(Down, 4);
    u.key(Ok, 5);
    assert_eq!(u.page, Page::Manual);
    assert!(u.scp().is_none());
}

#[test]
fn keyboard_all_printable_ascii_and_masked_secrets() {
    let mut ed = Editor::new(Field::Password, String::new());
    let mut chars = std::collections::BTreeSet::new();
    for _ in 0..3 {
        chars.extend(ed.keys().iter().copied());
        ed.key(Next, Lang::En);
    }
    assert!(chars.into_iter().eq(32..127));
    ed.key(Ok, Lang::En);
    assert_eq!(ed.display(), "•|");
    ed.key(X, Lang::En);
    assert_eq!(ed.display(), "|");
    assert!(matches!(ed.key(Done, Lang::En), Edit::Stay));
    assert!(ed.hint.is_some());
    assert!(matches!(ed.key(Back, Lang::En), Edit::Cancel));
    assert!(keyboard(true)[4].contains(&66));
    assert!(keyboard(true)[5].contains(&65));
    assert!(keyboard(false)[4].contains(&65));
    assert!(keyboard(false)[5].contains(&66));
}

#[test]
fn editor_checks_ports_and_vless_identifiers() {
    for (field, text, valid) in [
        (Field::Port, "0", false),
        (Field::Port, "1", true),
        (Field::LocalPort, "65536", false),
        (Field::LocalPort, "65535", true),
        (Field::Uuid, "1234", false),
        (Field::Uuid, "00000000-0000-0000-0000-000000000001", true),
        (Field::ShortId, "abc", false),
        (Field::ShortId, "1122", true),
        (Field::Server, "https://example.org", false),
    ] {
        let mut ed = Editor::new(field, text.into());
        assert_eq!(matches!(ed.key(Done, Lang::En), Edit::Save), valid);
    }
}

#[test]
fn protocol_fields_match_the_generated_config_and_do_not_leak_credentials() {
    let mut f = Form::new(Some(Manual {
        name: "Example".into(),
        server: "proxy.example.org".into(),
        port: 443,
        ..Manual::default()
    }));
    for p in [Protocol::Socks5, Protocol::Http] {
        assert_eq!(f.draft.protocol, p);
        assert!(f.complete() && clash::config::manual(&f.draft).is_ok());
        f.cycle(Field::Auth);
        assert!(!f.complete());
        f.set(Field::User, "example".into());
        f.set(Field::Password, "fixture".into());
        assert_eq!(f.value(Field::Password, Lang::En), "••••••••");
        assert!(f.complete() && clash::config::manual(&f.draft).is_ok());
        f.cycle(Field::Protocol);
        assert!(f.draft.username.is_empty() && f.draft.password.is_empty());
    }
    assert_eq!(f.draft.protocol, Protocol::Shadowsocks);
    f.set(Field::Password, "fixture".into());
    for _ in 0..5 {
        assert!(clash::config::manual(&f.draft).is_ok());
        f.cycle(Field::Cipher);
    }
    f.cycle(Field::Protocol);
    assert_eq!(f.draft.protocol, Protocol::Vless);
    assert!(!f.complete());
    f.set(Field::Uuid, "00000000-0000-0000-0000-000000000001".into());
    f.set(Field::ServerName, "server.example.org".into());
    f.set(Field::PublicKey, "A".repeat(43));
    f.set(Field::ShortId, "abcd".into());
    for field in [Field::MlKem, Field::Udp, Field::Fingerprint] {
        f.cycle(field);
    }
    assert!(f.complete() && clash::config::manual(&f.draft).is_ok());
    assert!(f.draft.password.is_empty());
}

#[test]
fn manual_navigation_tracks_focus_and_editor_cancellation() {
    let mut u = start(response(State::default()));
    u.key(Down, 2);
    u.key(Ok, 3);
    assert_eq!(u.page, Page::Manual);
    assert_eq!(u.visible(), 4);
    u.key(Ok, 4);
    u.key(Ok, 5);
    u.key(Back, 6);
    assert!(u.form.draft.name.is_empty());
    u.key(Right, 7);
    for _ in 0..3 {
        u.key(Ok, 8);
    }
    assert_eq!(u.form.draft.protocol, Protocol::Vless);
    for _ in 0..26 {
        u.key(Down, 9);
        assert!((u.top..u.top + 4).contains(&u.selected));
    }
    u.scroll(1., 10);
    assert_eq!(u.top + 4, u.rows.len());
    assert!(u.selected >= u.top);
    u.scroll(0., 11);
    assert!(u.selected < 4);
    select(&mut u, Item::Field(Field::Protocol));
    u.key(Ok, 12);
    assert_eq!(u.rows[u.selected], Item::Field(Field::Protocol));
    assert_eq!(u.form.draft.protocol, Protocol::Socks5);
}

#[test]
fn edited_manual_waits_for_validation_and_back_discards_it() {
    let m = Manual {
        name: "saved".into(),
        server: "host.example.org".into(),
        port: 1080,
        ..Manual::default()
    };
    let mut u = start(Reply {
        manual: Some(m.clone()),
        ..response(saved(false))
    });
    select(&mut u, Item::Manual);
    u.key(Ok, 11);
    assert!(matches!(
        u.next_command(12),
        Some(Action::ValidateManual(_))
    ));
    u.receive(
        Reply {
            manual: Some(m.clone()),
            preview: Some(candidate()),
            ..response(saved(false))
        },
        20,
    );
    assert!(u.can_power());
    u.key(Ok, 21);
    assert!(!u.can_power());
    u.key(Ok, 22);
    u.key(Done, 23);
    assert!(!u.can_power());
    assert!(matches!(u.next_command(24),Some(Action::ValidateManual(d)) if d.name=="saved1"));
    u.key(Back, 25);
    u.receive(
        Reply {
            preview: Some(candidate()),
            ..response(saved(false))
        },
        26,
    );
    assert_eq!(u.page, Page::Home);
    assert!(u.preview.is_none());
    assert!(matches!(u.next_command(27), Some(Action::Discard)));
    u.receive(
        Reply {
            manual: Some(m),
            ..response(saved(false))
        },
        28,
    );
    u.key(Ok, 29);
    assert_eq!(u.form.draft.name, "saved");
}
