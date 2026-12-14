# Clash

面向 R36S 的 Gizlet OS 后台网络服务。`clash-settings` 提供中文和英文手柄界面，`clash-service` 负责配置、启动和恢复，随包提供 Mihomo v1.19.35。退出设置后代理继续运行。

## 安装和使用

使用支持独立服务设置程序的 Gizlet OS、Runtime 1 与 64 位 ARM 设备。安装 `dist/` 下的 `aarch64-unknown-linux-gnu-lite.gzl` 后，进入 **服务 → Clash → 打开设置**。也可以先把安装包传到掌机，在设备上用 `gizlet install` 安装。安装后系统可能启动监督进程，首次配置生效前没有代理监听端口。

- **首页**。上下或左右循环移动，A 确认或切换当前值，B 返回。模式可选规则、全局或直连。选择组只列出配置实际提供的节点。自动策略组只读。恢复上一份和清除本档案数据需要再次确认。
- **文件配置**。进入时读取 `config.yaml`。文件变化后选「重新读取」，有效或格式错误的结果在该行短暂显示。涉及远程依赖时先检查域名，再确认是否允许内核获取数据。上传不会替换正在运行的配置。
- **手动配置**。选择 HTTP、SOCKS5、Shadowsocks 或 VLESS（TCP + REALITY + Vision）。选择字段后用屏幕键盘输入，X 退格，L1 / R1 切换字符页，Start 完成，B 取消。密码默认遮盖。

配置通过校验后，**长按 Y 一秒**生效。提前松开或失焦会取消。服务运行期间，长按 Y 停止整个服务。应用不同配置用「切换配置」。在首页重新长按 Y 启用上次保存的配置。Fn 返回启动器。停止服务不会修改系统的「开机启动」选项。

### 从电脑上传

第一次上传前打开一次设置，确保上传文件已由服务预建。电脑和掌机应在同一个可信局域网，先在 Gizlet OS 的远程连接设置中配置 SSH。进入文件配置页，按页面显示的实际 IP 发送文件。以下使用示例地址。

```bash
scp config.yaml root@192.0.2.36:/run/gizlet/profile/services/io.github.sid9017.gizlet-clash/config.yaml
```

使用 OpenSSH 的默认 SFTP 模式直接覆盖已有文件。确认 `scp` 成功后再重新读取。当前档案通过绑定挂载指向启动卡上的数据分区。私有目录权限为 `0700`，上传文件为服务 UID 所有的 `0600` 普通文件。上传文件缺失或属主错误时，选择「重建上传文件」后重新上传。此操作清空上传件，保留已提交的运行版本。不要把配置或登录凭据提交到仓库。

### 转发范围

默认仅在回环地址提供代理。没有指定端口时，客户端可将 HTTP 或 SOCKS5 代理设为 `127.0.0.1:7890`。配置中已有的有效 `mixed-port`、`port` 和 `socks-port` 优先。保留认证、规则和策略组。使用本机代理时，需在其他应用中指定代理地址。其他本机进程也能访问监听端口。导入文件不能自行打开 TUN、外部控制器或局域网监听。

### 整机代理（TUN）

先启动 Clash，再在首页选择「整机代理」，按 A 并再次确认开启。关闭时同样操作，恢复为本机代理。开关默认为关，按用户档案保存。切换时会重启内核，已有连接可能中断。停止整个服务会撤销本次路由，正常启动时恢复已确认的偏好。

- 在 Linux 上需要可读写的 `/dev/net/tun`、`iproute2` 和服务的 `CAP_NET_ADMIN`。监督进程打开非持久接口 `gzlclash0`，Mihomo 只继承该接口的文件描述符。
- 通过独立路由表 `20361` 和优先级 `31000` 起的策略规则接管普通应用的公网流量。保留回环、局域网、已有更具体的路由、TCP 22 端口和服务自身流量的直连路径。配置为 `ipv6: false` 时仅接管 IPv4，IPv6 继续走系统原路由。
- 开启整机代理时，Clash 自动处理应用通过系统 DNS 地址 `127.0.0.53` 发出的查询，以及普通 TCP/UDP 53 查询（包括直发私网网关的查询）。手动配置和没有 DNS 段的配置默认使用 Fake-IP。已有的上游、模式及自定义过滤策略继续生效。若要保留系统解析，在 YAML 的 `dns` 下设置 `enable: false`。
- Gizlet OS 的 systemd-resolved 会把上游查询绑定到 Wi-Fi。Clash 使用临时接口 `gzldns0` 给系统解析器地址添加一条 `/32` 路由，只在该接口开启 `route_localnet`，在本机回环地址与 Mihomo 的临时 DNS 端口之间转发。关闭或退出时接口与路由一同释放，无需修改 Wi-Fi、`/etc/resolv.conf` 或上传件。内核要用系统上游时改用 resolved 的 `127.0.0.54`，避免查询循环。没有自定义过滤和分流策略时，`.lan`、`.local`、`.home.arpa` 使用系统上游，能否解析取决于该网络。应用的 DNS 缓存可能在切换后继续生效。
- 接管范围不包括应用自带的加密 DNS、直接调用 resolved 的 D-Bus 接口、绑定物理网卡的请求或其他回环解析器。
- 使用 Fake-IP 且配置未指定 `sniffer` 时，整机代理会尝试从 TCP 443 的 TLS 握手里读取可见的服务器名称（SNI），让节点按域名转发只有目标 IP 的 HTTPS 请求。此功能不解密网页内容，不覆盖已有域名映射。配置 `sniffer: {enable: false}` 可关闭。DNS 完全无响应、没有可见 SNI 或使用 QUIC 时，这项补救不一定有效。
- 如果规则模式能访问而全局模式不能，请检查 `GLOBAL` 组的当前选择。选中 `DIRECT` 时，流量仍会直连。
- 检测到接口或策略冲突时取消启用。内核异常退出、路由失效或所有上游消失时尝试恢复本机代理，并关闭此档案的 TUN 开关。此时其他应用可能直接联网。恢复网络后可再次开启。

### 配置与恢复

支持单个 UTF-8 YAML 文档（含 BOM），最大 8 MiB。导入完整 Clash 配置，保留 Mihomo 兼容字段。仅有订阅地址、分享链接或 Base64 节点列表的文件不能直接导入。本地依赖使用当前服务目录下的 `resources/` 相对路径。依赖文件应由同一服务用户持有，不允许软链接、硬链接和跨目录路径。

服务把原文件和实际运行副本分开保存。仅在核对文件摘要、完成内核校验并检查本机端口、模式和策略组后提交新的当前版本。端口冲突时更换本机端口后重试。失败时尝试重新启动上一个已提交版本，切换时原有连接可能断开。设置和控制接口使用私有 Unix 套接字。原始 YAML、手动节点凭据和缓存可能包含敏感数据，保存在档案私有目录中，未加密。系统升级或卸载会保留数据。需要清除时请先在首页执行「清除本档案配置」。

## 构建与测试

需要 Rust 1.88 或更新版本、Linux ARM64 Rust 目标、Python 3.11+，交叉链接使用 Zig 0.15.2。包内的服务和设置程序都使用这个仓库的 `Cargo.lock`。构建时下载并验证固定版本内核，离线构建可预先设置 `MIHOMO_ARCHIVE` 为官方 `mihomo-linux-arm64-v1.19.35.gz` 的绝对路径。

```bash
rustup target add aarch64-unknown-linux-gnu
```

```bash
./scripts/dev.sh build
```

```bash
./scripts/dev.sh test
```

```bash
./scripts/dev.sh package
```

真实内核集成测试使用临时目录和回环地址，不需要外部节点。将 `CLASH_TEST_CORE` 设为与主机兼容的 Mihomo v1.19.35 可执行文件的绝对路径。请使用较短的临时目录路径，以免超出系统 Unix 套接字长度上限。

```bash
./scripts/dev.sh test --test service -- --include-ignored
```

### 隔离容器测试

构建 Linux ARM64 服务后，将 `CLASH_TEST_CORE` 设为校验过的 Linux ARM64 Mihomo 可执行文件的绝对路径。可以通过 `CLASH_TEST_SERVICE` 指定从安装包中提取的服务程序。测试镜像构建需要 Debian 软件源，运行测试时使用 `--network=none`，不挂载宿主机网络。容器需要支持 `/dev/net/tun`。测试使用临时密钥、自建 SSH 会话、虚拟网卡和模拟 SOCKS 上游。检查双栈转发、DNS、服务 UID 例外、开启失败、切网、强制退出、规则回收和 IPv4 单栈行为。

```bash
./tests/tun-container.sh
```

### 桌面调试

设置 `CLASH_CORE` 为桌面版 Mihomo 的绝对路径，`CLASH_DEV_DIR` 为私有的短绝对路径，`GIZLET_FONT_DIR` 指向包含 `GizletSans-Regular.ttf` 和 `GizletSans-Bold.ttf` 的目录。动态库搜索路径需包含 raylib 6.0（Linux `libraylib.so.600` 或 macOS `libraylib.600.dylib`）。设置 `GIZLET_LANG=zh-CN` 可显示中文，`GIZLET_SWAP_AB=1` 交换 A/B，`GIZLET_REDUCE_MOTION=1` 减少动效。桌面使用方向键、Enter、Esc 和长按 Y。桌面代理独立于 UI 运行，调试结束后请用 Y 关闭。

```bash
./scripts/dev.sh run
```

## 发布

`gizlet.toml` 声明服务 ID `io.github.sid9017.gizlet-clash`，中英文均显示为 Clash。`.github/workflows/store-ci.yml` 负责开发版、标签版和对应源码。稳定版发布前需在掌机完成安装、升级、移除、SSH 上传、输入映射、网络与恢复验证，再检查商店的 `ready`、`listed` 状态和实际安装版本。第三方许可及源码构建说明见 [ASSETS.md](ASSETS.md)。
