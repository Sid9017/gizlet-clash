//! Controller state, independent of both the display and the blocking service client.
use super::form::{Edit, Editor, Field, Form};
use clash::{Action, Error, Manual, Preview, Reply, State};
use std::{collections::VecDeque, net::IpAddr};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}
impl Lang {
    pub fn t<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        if self == Self::Zh {
            zh
        } else {
            en
        }
    }
    pub fn on_off(self, on: bool) -> &'static str {
        if on {
            self.t("开启", "On")
        } else {
            self.t("关闭", "Off")
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    X,
    Prev,
    Next,
    Done,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    File,
    Manual,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Mode,
    Group(usize),
    Tun,
    File,
    Manual,
    Restore,
    Clear,
    Reload,
    Rebuild,
    Switch,
    Port,
    Download,
    Domain(usize, usize),
    Adjustment(usize),
    Field(Field),
    Retry,
}

pub const DOMAIN_CHUNK: usize = 28;

pub struct Ui {
    pub lang: Lang,
    pub swapped: bool,
    pub reduced: bool,
    pub page: Page,
    pub state: State,
    pub preview: Option<Preview>,
    pub form: Form,
    pub editor: Option<Editor>,
    pub ip: Option<IpAddr>,
    pub error: Option<Error>,
    poll_error: Option<Error>,
    retry_port: bool,
    pub rows: Vec<Item>,
    pub selected: usize,
    pub top: usize,
    pub confirm: bool,
    pub highlight: Option<u64>,
    pub flash: Option<(u64, bool)>,
    pub exit: bool,
    pub loaded: bool,
    last_home: Item,
    saved: Option<Manual>,
    held: bool,
    hold_start: Option<u64>,
    // At most one call is executing. Repeated reads/edits replace the pending
    // candidate and suppress the obsolete reply, even across page changes.
    pending: VecDeque<Action>,
    active: Option<Action>,
    obsolete: bool,
    poll_at: u64,
}

impl Ui {
    pub fn new(lang: Lang, swapped: bool, reduced: bool) -> Self {
        Self {
            lang,
            swapped,
            reduced,
            page: Page::Home,
            state: State::default(),
            preview: None,
            form: Form::new(None),
            editor: None,
            ip: None,
            error: None,
            poll_error: None,
            retry_port: false,
            rows: vec![Item::File, Item::Manual],
            selected: 0,
            top: 0,
            confirm: false,
            highlight: None,
            flash: None,
            exit: false,
            loaded: false,
            last_home: Item::File,
            saved: None,
            held: false,
            hold_start: None,
            pending: VecDeque::new(),
            active: None,
            obsolete: false,
            poll_at: 0,
        }
    }

    pub fn next_command(&mut self, now: u64) -> Option<Action> {
        if self.active.is_some() {
            return None;
        }
        let action = self
            .pending
            .pop_front()
            .or_else(|| (now >= self.poll_at).then_some(Action::Status))?;
        self.active = Some(action.clone());
        Some(action)
    }

    fn commands(&self) -> impl Iterator<Item = &Action> {
        self.active
            .iter()
            .filter(|_| !self.obsolete)
            .chain(self.pending.iter())
    }

    pub fn locked(&self) -> bool {
        self.commands().any(|a| {
            matches!(
                a,
                Action::Apply
                    | Action::Start
                    | Action::Stop
                    | Action::Restore
                    | Action::Clear
                    | Action::Rebuild
                    | Action::Mode(_)
                    | Action::Select { .. }
                    | Action::Tun(_)
            )
        })
    }

    pub fn checking(&self) -> bool {
        self.commands().any(|a| {
            matches!(
                a,
                Action::Read
                    | Action::ValidateManual(_)
                    | Action::ConfirmDependencies
                    | Action::Port(_)
            )
        })
    }

    pub fn same(&self) -> bool {
        self.state.saved
            && self.preview.as_ref().is_some_and(|p| {
                p.validated && p.digest == self.state.digest && p.port == self.state.port
            })
    }

    pub fn ready(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| p.validated) && !self.checking()
    }

    pub fn can_power(&self) -> bool {
        !self.locked()
            && (self.state.running
                || (self.editor.is_none()
                    && if self.page == Page::Home {
                        self.state.saved
                    } else {
                        self.ready()
                    }))
    }

    pub fn progress(&self, now: u64) -> Option<f32> {
        self.hold_start
            .map(|start| (now.saturating_sub(start) as f32 / 1000.).min(1.))
    }

    pub fn power(&mut self, down: bool, focused: bool, now: u64) {
        let pressed = down && !self.held;
        self.held = down;
        if !down || !focused || !self.can_power() {
            self.hold_start = None;
            return;
        }
        if pressed {
            self.hold_start = Some(now);
        }
        if self
            .hold_start
            .is_some_and(|t| now.saturating_sub(t) >= 1000)
        {
            self.hold_start = None;
            self.confirm = false;
            let op = if self.state.running {
                Action::Stop
            } else if self.page == Page::Home {
                Action::Start
            } else {
                Action::Apply
            };
            self.pending.push_back(op);
        }
    }

    pub fn visible(&self) -> usize {
        match self.page {
            Page::Home if !self.state.saved => 2,
            Page::Home => 5,
            Page::File => 3,
            Page::Manual => 4,
        }
    }

    fn focus(&mut self, index: usize, now: u64) {
        if self.selected != index {
            self.highlight = Some(now);
            self.confirm = false;
            self.hold_start = None;
        }
        self.selected = index;
        self.ensure_visible();
    }

    fn ensure_visible(&mut self) {
        self.top = self
            .top
            .min(self.rows.len().saturating_sub(self.visible()))
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(self.visible()));
    }

    pub fn scroll(&mut self, fraction: f32, now: u64) {
        if self.locked() || self.editor.is_some() {
            return;
        }
        let count = self.rows.len().saturating_sub(self.visible());
        if count != 0 {
            self.top = (fraction.clamp(0., 1.) * count as f32).round() as usize;
            self.focus(
                self.selected.clamp(self.top, self.top + self.visible() - 1),
                now,
            );
        }
    }

    pub fn problem(&self) -> Option<Error> {
        self.error.or(self.poll_error).or_else(|| {
            (self.page == Page::Home)
                .then_some(self.state.fault)
                .flatten()
        })
    }

    fn rebuild(&mut self, prefer: Option<Item>, now: u64) {
        let old = self.rows[self.selected];
        let mut rows = Vec::new();
        if self.problem() == Some(Error::Conflict)
            && (self.preview.is_some() || (self.page == Page::Home && self.state.saved))
        {
            rows.push(Item::Port);
        }
        if self.page == Page::Home {
            if self.state.saved {
                rows.push(Item::Mode);
                rows.extend((0..self.state.groups.len()).map(Item::Group));
                rows.push(Item::Tun);
            }
            rows.extend([Item::File, Item::Manual]);
            if self.state.previous {
                rows.push(Item::Restore);
            }
            if self.state.saved {
                rows.push(Item::Clear);
            }
        } else {
            if self.page == Page::Manual {
                rows.extend(self.form.fields().into_iter().map(Item::Field));
            }
            if self.state.running && self.ready() && !self.same() {
                rows.push(Item::Switch);
            }
            if self.page == Page::File {
                rows.push(Item::Reload);
                if matches!(
                    self.error,
                    Some(Error::Permissions | Error::Missing | Error::TooLarge)
                ) {
                    rows.push(Item::Rebuild);
                }
            } else if self.error.is_some()
                && self.form.complete()
                && self.error != Some(Error::Conflict)
            {
                rows.push(Item::Retry);
            }
            if let Some(p) = &self.preview {
                if !p.validated && !p.domains.is_empty() {
                    for (i, domain) in p.domains.iter().enumerate() {
                        rows.extend(
                            (0..domain.chars().count().div_ceil(DOMAIN_CHUNK))
                                .map(|part| Item::Domain(i, part)),
                        );
                    }
                    rows.push(Item::Download);
                }
                rows.extend((0..p.adjustments.len()).map(Item::Adjustment));
            }
        }
        self.rows = rows;
        let next = prefer
            .and_then(|it| self.rows.iter().position(|i| *i == it))
            .unwrap_or(0);
        if self.rows[next] != old {
            self.highlight = Some(now);
            self.confirm = false;
            self.hold_start = None;
        }
        // Inserting a Switch row can move Reload without changing focus.
        self.selected = next;
        self.ensure_visible();
    }

    fn invalidate(&mut self) {
        self.preview = None;
        self.error = None;
        self.retry_port = false;
        self.flash = None;
        self.obsolete = self.active.is_some() && !matches!(self.active, Some(Action::Status));
        self.pending.retain(|a| matches!(a, Action::Discard));
    }

    fn discard(&mut self) {
        self.invalidate();
        if self.pending.is_empty() {
            self.pending.push_back(Action::Discard);
        }
    }

    fn validate(&mut self) {
        if self.form.complete() {
            self.invalidate();
            self.pending
                .push_back(Action::ValidateManual(self.form.draft.clone()));
        } else {
            self.discard();
        }
    }

    fn open(&mut self, page: Page, now: u64) {
        if self.page == Page::Home {
            self.last_home = self.rows[self.selected];
            self.invalidate();
        } else {
            self.discard();
        }
        self.editor = None;
        self.confirm = false;
        self.hold_start = None;
        self.ip = None;
        self.top = 0;
        self.page = page;
        self.form = Form::new(if page == Page::Manual {
            self.saved.clone()
        } else {
            None
        });
        match page {
            Page::File => self.pending.push_back(Action::Read),
            Page::Manual if self.form.complete() => self.validate(),
            _ => {}
        }
        self.rebuild((page == Page::Home).then_some(self.last_home), now);
    }

    pub fn receive(&mut self, reply: Reply, now: u64) {
        let Some(action) = self.active.take() else {
            return;
        };
        self.poll_at = now + 2000;
        if std::mem::take(&mut self.obsolete) {
            return;
        }
        let mut prefer = self.loaded.then_some(self.rows[self.selected]);
        self.loaded = true;
        let status = matches!(action, Action::Status);
        let changed = match &action {
            Action::Mode(_) => self.state.mode != reply.state.mode,
            Action::Select { .. } => self.state.groups != reply.state.groups,
            Action::Tun(_) => self.state.tun != reply.state.tun,
            _ => false,
        };
        // A failed Stop can be accompanied by an unavailable status socket.
        // Keep the Stop affordance until the next successful status report.
        if reply.error.is_none()
            || (!status
                && !matches!(action, Action::Stop)
                && (reply.state.saved || !self.state.saved))
        {
            if self.state.running != reply.state.running || self.state.digest != reply.state.digest
            {
                self.hold_start = None;
                self.confirm = false;
            }
            self.state = reply.state;
            self.saved = reply.manual;
        }
        // A poll cannot consume a candidate, dismiss an action error, or restart an animation.
        self.poll_error = if status { reply.error } else { None };
        if !status && !matches!(action, Action::Discard) {
            if let Some(err) = reply.error {
                self.error = Some(err);
                if self.page == Page::File
                    && err == Error::Invalid
                    && matches!(action, Action::Read | Action::ConfirmDependencies)
                {
                    self.flash = Some((now, false));
                    self.error = None;
                    prefer = Some(Item::Reload);
                }
                if err == Error::Conflict {
                    prefer = Some(Item::Port);
                }
                if matches!(
                    action,
                    Action::Read
                        | Action::ValidateManual(_)
                        | Action::ConfirmDependencies
                        | Action::Port(_)
                        | Action::Apply
                ) {
                    self.preview = reply.preview;
                    if err == Error::Changed {
                        self.preview = None;
                    }
                }
            } else {
                if !matches!(action, Action::Stop) {
                    self.error = None;
                }
                match action {
                    Action::Apply | Action::Restore | Action::Clear => {
                        self.last_home = Item::Mode;
                        self.open(Page::Home, now);
                        return;
                    }
                    Action::Read
                    | Action::ValidateManual(_)
                    | Action::ConfirmDependencies
                    | Action::Port(_) => {
                        self.preview = reply.preview;
                        if std::mem::take(&mut self.retry_port) && self.preview.is_some() {
                            self.error = Some(Error::Conflict);
                            prefer = Some(Item::Port);
                        } else if self.page == Page::File && self.ready() {
                            self.flash = Some((now, true));
                            prefer = Some(Item::Reload);
                        }
                        if self
                            .preview
                            .as_ref()
                            .is_some_and(|p| !p.validated && !p.domains.is_empty())
                        {
                            prefer = Some(Item::Domain(0, 0));
                        }
                    }
                    Action::Mode(_) | Action::Select { .. } | Action::Tun(_) if changed => {
                        self.highlight = Some(now)
                    }
                    Action::Rebuild => {
                        self.invalidate();
                        self.pending.push_back(Action::Read);
                    }
                    Action::Stop => {
                        // Keep only the candidate still displayed on this page.
                        if matches!(
                            self.error,
                            Some(
                                Error::Busy | Error::Timeout | Error::Unavailable | Error::Stopped
                            )
                        ) {
                            self.error = None;
                        }
                    }
                    _ => {}
                }
            }
        }
        self.rebuild(prefer, now);
    }

    pub fn key(&mut self, key: Key, now: u64) {
        if self.locked() {
            return;
        }
        if let Some(ed) = self.editor.as_mut() {
            match ed.key(key, self.lang) {
                Edit::Stay => return,
                Edit::Cancel => self.editor = None,
                Edit::Save => {
                    let Some(ed) = self.editor.take() else {
                        return;
                    };
                    let field = ed.field;
                    let value = ed.finish();
                    if field == Field::LocalPort {
                        if let Ok(port) = value.parse::<u16>() {
                            self.pending.push_back(Action::Port(port));
                        }
                    } else if self.form.set(field, value) {
                        self.highlight = Some(now);
                        self.validate();
                        self.rebuild(Some(Item::Field(field)), now);
                    }
                }
            }
            self.hold_start = None;
            return;
        }
        match key {
            Key::Back if self.confirm => self.confirm = false,
            Key::Back if self.page == Page::Home => self.exit = true,
            Key::Back => self.open(Page::Home, now),
            Key::X if self.loaded => self.open(Page::File, now),
            Key::Up | Key::Left => {
                self.focus((self.selected + self.rows.len() - 1) % self.rows.len(), now)
            }
            Key::Down | Key::Right => self.focus((self.selected + 1) % self.rows.len(), now),
            Key::Ok if self.loaded => self.activate(now),
            _ => {}
        }
    }

    fn activate(&mut self, now: u64) {
        let item = self.rows[self.selected];
        if item == Item::Tun && !self.state.tun_available {
            return;
        }
        if matches!(
            item,
            Item::Restore | Item::Clear | Item::Tun | Item::Rebuild | Item::Download
        ) {
            self.confirm = !self.confirm;
            self.hold_start = None;
            if self.confirm {
                return;
            }
        }
        let action = match item {
            Item::File => return self.open(Page::File, now),
            Item::Manual => return self.open(Page::Manual, now),
            Item::Mode => {
                let next = match self.state.mode.as_str() {
                    "rule" => "global",
                    "global" => "direct",
                    _ => "rule",
                };
                Action::Mode(next.into())
            }
            Item::Group(i) => {
                let group = &self.state.groups[i];
                if !group.selectable || group.choices.len() < 2 {
                    return;
                }
                let next = group
                    .choices
                    .iter()
                    .position(|s| *s == group.selected)
                    .map_or(0, |i| (i + 1) % group.choices.len());
                Action::Select {
                    group: group.name.clone(),
                    node: group.choices[next].clone(),
                }
            }
            Item::Tun => Action::Tun(!self.state.tun),
            Item::Clear => Action::Clear,
            Item::Restore => Action::Restore,
            Item::Switch if self.ready() && self.state.running && !self.same() => Action::Apply,
            Item::Port if self.page == Page::Home => {
                // Port operates on candidates only. Stage and show the source
                // first so a replacement upload always gets a fresh review.
                self.open(
                    if self.state.manual {
                        Page::Manual
                    } else {
                        Page::File
                    },
                    now,
                );
                self.retry_port = true;
                return;
            }
            Item::Port if !self.checking() => {
                let p = self.preview.as_ref().map_or(self.state.port, |p| p.port);
                self.editor = Some(Editor::new(
                    Field::LocalPort,
                    if p == 0 {
                        "7892".into()
                    } else {
                        p.saturating_add(2).to_string()
                    },
                ));
                self.hold_start = None;
                return;
            }
            Item::Rebuild => Action::Rebuild,
            Item::Reload => {
                self.invalidate();
                self.rebuild(Some(Item::Reload), now);
                Action::Read
            }
            Item::Download if !self.checking() => Action::ConfirmDependencies,
            Item::Retry => {
                self.validate();
                self.rebuild(None, now);
                return;
            }
            Item::Field(field) => {
                self.editor = self.form.editor(field);
                if self.editor.is_some() {
                    self.hold_start = None;
                } else if self.form.cycle(field) {
                    self.hold_start = None;
                    self.highlight = Some(now);
                    self.validate();
                    self.rebuild(Some(item), now);
                }
                return;
            }
            _ => return,
        };
        self.hold_start = None;
        self.pending.push_back(action);
    }
}
