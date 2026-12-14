//! Only presentation-safe strings enter the glyph atlas. Never echo service
//! output, raw YAML, arbitrary paths or credentials in a diagnostic.
use super::ui::{Item, Lang, Page, Ui, DOMAIN_CHUNK};
use clash::{Error, ID};
use std::net::IpAddr;

pub fn error_message(e: Error, l: Lang) -> &'static str {
    match e {
        Error::Missing => l.t("等待上传 config.yaml", "Waiting for config.yaml"),
        Error::Permissions => l.t(
            "文件不可读或权限有误，请重建上传文件",
            "Check permissions or recreate the upload file",
        ),
        Error::Changed => l.t("文件已更改，请重新读取", "File changed. Reload the file"),
        Error::TooLarge => l.t(
            "文件超过 8 MiB，请缩小后重新上传",
            "File exceeds 8 MiB. Upload a smaller file",
        ),
        Error::Invalid => l.t(
            "校验失败，请检查配置",
            "Validation failed. Check your settings",
        ),
        Error::Unsafe => l.t("含不安全的配置项或文件路径", "Unsafe setting or file path"),
        Error::MissingResource => l.t(
            "缺少本地依赖，请检查 resources/",
            "Missing local file. Check resources/",
        ),
        Error::Download => l.t(
            "依赖下载失败，请检查网络后重试",
            "Dependency download failed. Check the network",
        ),
        Error::Timeout => l.t("操作超时，请重试", "Timed out. Try again"),
        Error::Conflict => l.t(
            "本机端口已占用，请更换端口",
            "Local port in use. Choose another port",
        ),
        Error::Storage => l.t(
            "存储异常，请检查剩余空间和权限",
            "Check free space and file permissions",
        ),
        Error::Core => l.t(
            "代理内核异常，请检查配置后重试",
            "Core error. Check the configuration and retry",
        ),
        Error::Stopped => l.t(
            "服务已关闭，请先长按 Y 启用",
            "Service stopped. Hold Y to start",
        ),
        Error::Busy => l.t(
            "文件或服务正忙，请稍后重试",
            "File or service busy. Try again shortly",
        ),
        Error::Unavailable => l.t(
            "服务不可用，请稍后重试",
            "Service unavailable. Try again shortly",
        ),
        Error::Network => l.t(
            "网络不可用，请检查连接",
            "Network unavailable. Check the connection",
        ),
    }
}

fn short(s: &str) -> String {
    let mut chars = s.chars().filter(|c| {
        !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    });
    let mut t = chars.by_ref().take(80).collect::<String>();
    if chars.next().is_some() {
        t.push('…');
    }
    t
}

impl Ui {
    pub fn scp(&self) -> Option<String> {
        if self.page != Page::File {
            return None;
        }
        let host = match self.ip? {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("[{ip}]"),
        };
        Some(format!(
            "scp config.yaml root@{host}:/run/gizlet/profile/services/{ID}/config.yaml"
        ))
    }
    pub fn title(&self) -> &'static str {
        match self.page {
            Page::Home => "Clash",
            Page::File => self.lang.t("文件配置", "File setup"),
            Page::Manual => self.lang.t("手动配置", "Manual setup"),
        }
    }
    pub fn status(&self) -> &'static str {
        let l = self.lang;
        if !self.loaded {
            l.t("读取中…", "Loading…")
        } else if self.locked() {
            l.t("处理中…", "Working…")
        } else if self.checking() {
            l.t("校验中…", "Checking…")
        } else if self.same() {
            l.t("当前配置", "In use")
        } else if self.state.running && self.state.tun {
            l.t("整机代理", "All apps")
        } else if self.state.running {
            l.t("本机代理", "Local proxy")
        } else if self.ready() {
            l.t("就绪", "Ready")
        } else if self.rows.contains(&Item::Download) {
            l.t("待确认", "Review")
        } else if self.page == Page::Manual {
            l.t("待填写", "Incomplete")
        } else if self.state.saved {
            l.t("已关闭", "Off")
        } else {
            l.t("待配置", "Not set up")
        }
    }
    pub fn power_label(&self) -> &'static str {
        if self.state.running {
            self.lang.t("Y 关闭", "Y Stop")
        } else if self.page == Page::Home {
            self.lang.t("Y 生效", "Y Start")
        } else {
            self.lang.t("Y 生效", "Y Apply")
        }
    }
    pub fn source(&self) -> Option<String> {
        if self.page != Page::Home || !self.state.saved {
            return None;
        }
        let source = if self.state.manual {
            self.lang.t("手动配置", "Manual")
        } else {
            "config.yaml"
        };
        Some(format!("{source}    127.0.0.1:{}", self.state.port))
    }
    pub fn keyboard_hint(&self) -> String {
        let back = if self.swapped { "A" } else { "B" };
        let accept = if self.swapped { "B" } else { "A" };
        let pages = if self.editor.as_ref().is_some_and(|ed| ed.rows() > 1) {
            self.lang.t("L/R 翻页    ", "L/R Page   ")
        } else {
            ""
        };
        match self.lang {
            Lang::Zh => format!("{accept} 输入    {back} 取消    X 退格    {pages}Start 完成"),
            Lang::En => format!("{accept} Type   {back} Cancel   X Delete   {pages}Start Done"),
        }
    }
    pub fn row_label(&self, item: Item, confirm: bool, now: u64) -> (String, String, f32) {
        let l = self.lang;
        let mut alpha = 1.;
        let (name, value) = match item {
            Item::File => (l.t("文件配置", "File setup"), "config.yaml"),
            Item::Manual => (
                l.t("手动配置", "Manual setup"),
                l.t("单个节点", "Single server"),
            ),
            Item::Mode => (
                l.t("模式", "Mode"),
                match self.state.mode.as_str() {
                    "rule" => l.t("规则", "Rule"),
                    "global" => l.t("全局", "Global"),
                    "direct" => l.t("直连", "Direct"),
                    _ => "–",
                },
            ),
            Item::Group(i) => {
                let g = &self.state.groups[i];
                let name = if g.name == "节点选择" {
                    l.t("节点", "Server").into()
                } else {
                    short(&g.name)
                };
                let label = if g.selectable {
                    name
                } else {
                    format!("{} · {name}", l.t("自动", "Auto"))
                };
                return (label, short(&g.selected), alpha);
            }
            Item::Tun if confirm && self.state.tun => (
                l.t("确认关闭", "Disable proxy?"),
                l.t("恢复本机代理", "Local only"),
            ),
            Item::Tun if confirm => (
                l.t("确认开启", "Enable proxy?"),
                l.t("影响所有应用", "Affects all apps"),
            ),
            Item::Tun => (
                l.t("整机代理", "All apps"),
                if self.state.tun_available {
                    l.on_off(self.state.tun)
                } else if self.state.running {
                    l.t("设备不支持", "Unavailable")
                } else {
                    l.t("先启动服务", "Start service first")
                },
            ),
            Item::Restore if confirm => (
                l.t("确认恢复", "Restore?"),
                l.t("替换当前配置", "Replace current setup"),
            ),
            Item::Restore => (l.t("恢复上一份", "Restore previous"), ""),
            Item::Clear if confirm => (
                l.t("确认清除", "Clear profile?"),
                l.t("删除配置与缓存", "Delete settings & cache"),
            ),
            Item::Clear => (l.t("清除本档案配置", "Clear profile settings"), ""),
            Item::Rebuild if confirm => (
                l.t("确认重建", "Recreate?"),
                l.t("清空上传文件", "Erase upload file"),
            ),
            Item::Rebuild => (l.t("重建上传文件", "Recreate upload file"), ""),
            Item::Port => (
                l.t("更换本机端口", "Change local port"),
                l.t("重试", "Retry"),
            ),
            Item::Switch => (
                l.t("切换配置", "Switch setup"),
                l.t("保留上一份", "Keep previous"),
            ),
            Item::Reload => {
                let mut message = "";
                if let Some((time, valid)) = self.flash {
                    let elapsed = now.saturating_sub(time);
                    if elapsed < 1600 {
                        message = if valid {
                            l.t("有效", "Valid")
                        } else {
                            l.t("格式错误", "Invalid format")
                        };
                        if !self.reduced {
                            alpha = (elapsed as f32 / 160.)
                                .min((1600 - elapsed) as f32 / 400.)
                                .min(1.);
                        }
                    }
                }
                (l.t("重新读取", "Reload"), message)
            }
            Item::Download if confirm => (
                l.t("确认下载", "Allow download?"),
                l.t("访问以上域名", "Listed domains only"),
            ),
            Item::Download => (
                l.t("下载远程依赖", "Fetch dependencies"),
                l.t("需要联网", "Online"),
            ),
            Item::Retry => (l.t("重新校验", "Retry validation"), ""),
            Item::Domain(i, part) => {
                let domain = &self.preview.as_ref().unwrap().domains[i];
                let chunk = domain
                    .chars()
                    .skip(part * DOMAIN_CHUNK)
                    .take(DOMAIN_CHUNK)
                    .collect();
                return (
                    if part == 0 {
                        format!("{} {}", l.t("域名", "Host"), i + 1)
                    } else {
                        String::new()
                    },
                    chunk,
                    alpha,
                );
            }
            Item::Adjustment(i) => {
                let p = self.preview.as_ref().unwrap();
                let name = &p.adjustments[i];
                let detail = match name.as_str() {
                    "bind-address" => "127.0.0.1".into(),
                    "mixed-port" | "port" | "socks-port" => p.port.to_string(),
                    "size-limit" => l.t("已限制", "Capped").into(),
                    _ => l.t("已禁用", "Disabled").into(),
                };
                return (short(name), detail, alpha);
            }
            Item::Field(f) => return (f.title(l).into(), short(&self.form.value(f, l)), alpha),
        };
        (name.into(), value.into(), alpha)
    }
}
