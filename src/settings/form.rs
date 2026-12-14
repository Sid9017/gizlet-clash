//! The inline editor owns a scratch string. Cancelling never changes the draft.
use super::{Key, Lang};
use clash::{Manual, Protocol};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Protocol,
    Server,
    Port,
    Auth,
    User,
    Password,
    Cipher,
    Transport,
    Uuid,
    ServerName,
    Fingerprint,
    PublicKey,
    ShortId,
    MlKem,
    Udp,
    LocalPort,
}

impl Field {
    pub fn title(self, l: Lang) -> &'static str {
        match self {
            Self::Name => l.t("名称", "Name"),
            Self::Protocol => l.t("协议", "Protocol"),
            Self::Server => l.t("主机", "Host"),
            Self::Port => l.t("端口", "Port"),
            Self::Auth => l.t("认证", "Authentication"),
            Self::User => l.t("用户名", "Username"),
            Self::Password => l.t("密码", "Password"),
            Self::Cipher => l.t("加密方式", "Cipher"),
            Self::Transport => l.t("传输", "Transport"),
            Self::Uuid => "UUID",
            Self::ServerName => l.t("服务器名称", "Server name"),
            Self::Fingerprint => l.t("指纹", "Fingerprint"),
            Self::PublicKey => l.t("公钥", "Public key"),
            Self::ShortId => l.t("短 ID", "Short ID"),
            Self::MlKem => "ML-KEM",
            Self::Udp => "UDP",
            Self::LocalPort => l.t("本机端口", "Local port"),
        }
    }

    fn numeric(self) -> bool {
        matches!(self, Self::Port | Self::LocalPort)
    }
    fn private(self) -> bool {
        matches!(
            self,
            Self::Password | Self::Uuid | Self::PublicKey | Self::ShortId
        )
    }

    fn problem(self, text: &str, l: Lang) -> Option<&'static str> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
        match self {
            Self::Port | Self::LocalPort if !matches!(text.parse::<u16>(), Ok(1..)) => {
                Some(l.t("端口范围为 1–65535", "Enter a port from 1 to 65535"))
            }
            Self::User if text.contains(':') => {
                Some(l.t("用户名不能含冒号", "Remove the colon from the username"))
            }
            Self::Name
                if matches!(
                    text.trim(),
                    "DIRECT"
                        | "REJECT"
                        | "REJECT-DROP"
                        | "PASS"
                        | "PASS-RULE"
                        | "COMPATIBLE"
                        | "GLOBAL"
                        | "节点选择"
                ) =>
            {
                Some(l.t("名称已保留，请更换", "Choose a different server name"))
            }
            Self::ShortId if text.len() > 16 || !text.len().is_multiple_of(2) || !hex(text) => {
                Some(l.t(
                    "短 ID 需要偶数个十六进制字符，最多 16 个",
                    "Use an even number of hex digits, up to 16",
                ))
            }
            Self::Uuid
                if !text
                    .split('-')
                    .map(|s| if hex(s) { s.len() } else { 0 })
                    .eq([8, 4, 4, 4, 12]) =>
            {
                Some(l.t(
                    "UUID 格式应为 8-4-4-4-12 位十六进制",
                    "Use a UUID in 8-4-4-4-12 hex format",
                ))
            }
            Self::PublicKey if text.len() != 43 || URL_SAFE_NO_PAD.decode(text).is_err() => {
                Some(l.t(
                    "请输入 43 位 REALITY 公钥",
                    "Enter the 43-character REALITY public key",
                ))
            }
            Self::Server | Self::ServerName
                if text.contains(['/', '@', '?', '#']) || text.contains(char::is_whitespace) =>
            {
                Some(l.t(
                    "仅输入主机名或 IP 地址",
                    "Enter just the hostname or IP address",
                ))
            }
            _ if text.trim().is_empty() && self != Self::ShortId => {
                Some(l.t("此项不能为空", "This field is required"))
            }
            _ => None,
        }
    }
}

pub struct Form {
    pub draft: Manual,
    auth: bool,
}

impl Form {
    pub fn new(saved: Option<Manual>) -> Self {
        let draft = saved.unwrap_or_else(|| Manual {
            port: 1080,
            ..Manual::default()
        });
        let auth = !draft.username.is_empty() || !draft.password.is_empty();
        Self { draft, auth }
    }

    pub fn fields(&self) -> Vec<Field> {
        use Field::*;
        let mut list = vec![Name, Protocol, Server, Port];
        match self.draft.protocol {
            clash::Protocol::Vless => list.extend([
                Transport,
                Uuid,
                ServerName,
                Fingerprint,
                PublicKey,
                ShortId,
                MlKem,
                Udp,
            ]),
            clash::Protocol::Shadowsocks => list.extend([Cipher, Password]),
            _ => {
                list.push(Auth);
                if self.auth {
                    list.extend([User, Password]);
                }
            }
        }
        list
    }

    fn text(&self, f: Field) -> Option<&str> {
        let d = &self.draft;
        Some(match f {
            Field::Name => &d.name,
            Field::Server => &d.server,
            Field::User => &d.username,
            Field::Password => &d.password,
            Field::Uuid => &d.uuid,
            Field::ServerName => &d.servername,
            Field::PublicKey => &d.public_key,
            Field::ShortId => &d.short_id,
            _ => return None,
        })
    }

    pub fn complete(&self) -> bool {
        self.draft.port != 0
            && self.fields().into_iter().all(|f| {
                self.text(f)
                    .is_none_or(|s| f.problem(s, Lang::En).is_none())
            })
    }

    pub fn value(&self, f: Field, l: Lang) -> String {
        let d = &self.draft;
        if let Some(text) = self.text(f) {
            return if text.is_empty() {
                if f == Field::ShortId {
                    l.t("可选", "Optional")
                } else {
                    l.t("待填写", "Required")
                }
                .into()
            } else if f.private() {
                "••••••••".into()
            } else {
                text.to_owned()
            };
        }
        match f {
            Field::Protocol => match d.protocol {
                Protocol::Http => "HTTP",
                Protocol::Socks5 => "SOCKS5",
                Protocol::Shadowsocks => "Shadowsocks",
                Protocol::Vless => "VLESS",
            },
            Field::Port => return d.port.to_string(),
            Field::Auth if self.auth => l.t("账号与密码", "User & password"),
            Field::Auth => l.t("无需认证", "None"),
            Field::Cipher => return d.cipher.to_ascii_uppercase(),
            Field::Transport => "TCP · REALITY · Vision",
            Field::Fingerprint => &d.fingerprint,
            Field::MlKem => l.on_off(d.mlkem),
            Field::Udp => l.on_off(d.udp),
            _ => "",
        }
        .to_owned()
    }

    pub fn editor(&self, f: Field) -> Option<Editor> {
        let value = if f == Field::Port {
            self.draft.port.to_string()
        } else {
            self.text(f)?.to_owned()
        };
        Some(Editor::new(f, value))
    }

    pub fn set(&mut self, f: Field, text: String) -> bool {
        let d = &mut self.draft;
        let target = match f {
            Field::Name => &mut d.name,
            Field::Server => &mut d.server,
            Field::User => &mut d.username,
            Field::Password => &mut d.password,
            Field::Uuid => &mut d.uuid,
            Field::ServerName => &mut d.servername,
            Field::PublicKey => &mut d.public_key,
            Field::ShortId => &mut d.short_id,
            Field::Port => {
                let port = text.parse::<u16>().unwrap_or_default();
                if port == 0 || port == d.port {
                    return false;
                }
                d.port = port;
                return true;
            }
            _ => return false,
        };
        if text == *target {
            return false;
        }
        *target = text;
        true
    }

    /// Only active fields may reach the service. Never reuse another protocol's credentials.
    pub fn cycle(&mut self, f: Field) -> bool {
        let d = &mut self.draft;
        match f {
            Field::Protocol => {
                let protocol = match d.protocol {
                    Protocol::Socks5 => Protocol::Http,
                    Protocol::Http => Protocol::Shadowsocks,
                    Protocol::Shadowsocks => Protocol::Vless,
                    Protocol::Vless => Protocol::Socks5,
                };
                self.auth = false;
                *d = Manual {
                    protocol,
                    name: std::mem::take(&mut d.name),
                    server: std::mem::take(&mut d.server),
                    port: d.port,
                    ..Manual::default()
                };
                if protocol == Protocol::Shadowsocks {
                    d.cipher = "aes-256-gcm".into();
                }
                if protocol == Protocol::Vless {
                    d.fingerprint = "chrome".into();
                    d.udp = true;
                }
            }
            Field::Auth => {
                self.auth = !self.auth;
                if !self.auth {
                    d.username.clear();
                    d.password.clear();
                }
            }
            Field::Cipher => {
                d.cipher = match d.cipher.as_str() {
                    "aes-256-gcm" => "aes-128-gcm",
                    "aes-128-gcm" => "aes-192-gcm",
                    "aes-192-gcm" => "chacha20-ietf-poly1305",
                    "chacha20-ietf-poly1305" => "xchacha20-ietf-poly1305",
                    _ => "aes-256-gcm",
                }
                .into()
            }
            Field::Fingerprint => {
                d.fingerprint = if d.fingerprint == "chrome" {
                    "firefox"
                } else {
                    "chrome"
                }
                .into()
            }
            Field::MlKem => d.mlkem = !d.mlkem,
            Field::Udp => d.udp = !d.udp,
            _ => return false,
        }
        true
    }
}

// Four 10-key rows per page, plus a strip of actions. Ports use just the first row.
const PAGES: [&[u8; 40]; 3] = [
    b"1234567890qwertyuiopasdfghjkl.zxcvbnm-:_",
    b"1234567890QWERTYUIOPASDFGHJKL.ZXCVBNM-:_",
    b"!@#$%^&*()-_=+[]{}\\|;:'\",.<>/?`~:./-+_@ ",
];

pub struct Editor {
    pub field: Field,
    text: String,
    page: usize,
    pub row: usize,
    pub column: usize,
    pub hint: Option<&'static str>,
}

pub enum Edit {
    Stay,
    Cancel,
    Save,
}

impl Editor {
    pub fn new(field: Field, text: String) -> Self {
        Self {
            field,
            text,
            page: 0,
            row: 0,
            column: 0,
            hint: None,
        }
    }
    pub fn rows(&self) -> usize {
        if self.field.numeric() {
            1
        } else {
            4
        }
    }
    pub fn keys(&self) -> &[u8] {
        &PAGES[self.page][..10 * self.rows()]
    }
    pub fn display(&self) -> String {
        let mut value = if self.field.private() {
            "•".repeat(self.text.chars().count())
        } else {
            self.text.clone()
        };
        value.push('|');
        value
    }
    pub fn actions(&self, l: Lang) -> Vec<String> {
        let mut items = vec![
            l.t("清空", "Clear").into(),
            l.t("退格", "Delete").into(),
            l.t("完成", "Done").into(),
            l.t("取消", "Cancel").into(),
        ];
        if !self.field.numeric() {
            items.push(format!("{} {}/3", l.t("翻页", "Page"), self.page + 1));
        }
        items
    }
    pub fn key(&mut self, key: Key, l: Lang) -> Edit {
        let rows = self.rows();
        let count = if self.field.numeric() { 4 } else { 5 };
        let cols = if self.row == rows { count } else { 10 };
        let mut save = false;
        match key {
            Key::Up | Key::Down => {
                self.row = (self.row + if key == Key::Up { rows } else { 1 }) % (rows + 1);
                let next = if self.row == rows { count } else { 10 };
                self.column = self.column * next / cols;
            }
            Key::Left => self.column = (self.column + cols - 1) % cols,
            Key::Right => self.column = (self.column + 1) % cols,
            Key::Back => return Edit::Cancel,
            Key::X => {
                self.text.pop();
                self.hint = None;
            }
            Key::Prev | Key::Next if rows > 1 => {
                self.page = (self.page + if key == Key::Prev { 2 } else { 1 }) % 3
            }
            Key::Done => save = true,
            Key::Ok if self.row == rows => match self.column {
                0 => {
                    self.text.clear();
                    self.hint = None;
                }
                1 => {
                    self.text.pop();
                    self.hint = None;
                }
                2 => save = true,
                3 => return Edit::Cancel,
                _ => self.page = (self.page + 1) % 3,
            },
            Key::Ok => {
                let ch = self.keys()[self.row * 10 + self.column] as char;
                if self.text.len() < if self.field.numeric() { 5 } else { 512 } {
                    self.text.push(ch);
                    self.hint = None;
                } else {
                    self.hint = Some(l.t("已达到长度上限", "Length limit reached"));
                }
            }
            _ => {}
        }
        if save {
            self.hint = self.field.problem(&self.text, l);
            if self.hint.is_none() {
                return Edit::Save;
            }
        }
        Edit::Stay
    }
    pub fn finish(self) -> String {
        self.text
    }
}
