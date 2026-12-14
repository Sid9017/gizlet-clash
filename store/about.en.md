# Clash

Use the D-pad to pick a server in a proxy group and switch between Rule, Global and Direct modes on your R36S. Bring your own server or complete Clash YAML configuration. Closing settings leaves an active proxy running.

## Start for the first time

Open **Services → Clash → Open settings**. Enter one server manually or import a file. On a fresh install, no proxy port is open. Move with the D-pad, press A to confirm or cycle through values, and press B to go back and discard unapplied changes. After validation, hold Y for one second to start.

## Import over SSH

1. Set up SSH credentials in the handheld's remote connection settings. Connect both devices to the same trusted network and stay in the same profile.
2. Open the file configuration page. In the computer folder containing `config.yaml`, run the command shown on the handheld. Verify the SSH fingerprint and use the default SFTP mode of recent OpenSSH versions. Replace the example IP below with your handheld's address.

```sh
scp config.yaml root@192.0.2.36:/run/gizlet/profile/services/io.github.sid9017.gizlet-clash/config.yaml
```

3. Wait for the transfer to succeed, then reload the file. Use a UTF-8 YAML file up to 8 MiB. Uploading leaves the active configuration untouched. While running, choose the option to switch configurations to apply changes. Holding Y for one second stops the service.

## Permissions and privacy

By default the proxy listens only on loopback. Point a proxy-aware app at the address shown on the home screen, normally `127.0.0.1:7890`. Other local processes can also use this port. Import only trusted configurations and review remote dependency domains before confirming. The installer lists `CAP_NET_ADMIN` for managing the TUN interface and routes in device-wide mode. This mode is off by default. Start Clash, choose All apps and confirm. All apps routes system stub queries and ordinary TCP/UDP port 53 requests through Clash. Manual profiles default to Fake-IP. Set `dns.enable: false` in an imported profile to keep system DNS. Turning off All apps or stopping the service restores the original DNS path. Other LAN traffic, SSH on TCP port 22 and service connections use the original network. With `ipv6: false`, IPv6 also follows system routes. If the uplink or core fails, Clash attempts to restore local proxy mode.

Start at boot is a separate system setting. Updates and uninstalling preserve data. To erase it, choose the clear option on the home screen and confirm before uninstalling. This stops the service and removes the upload, snapshots, node selections and cache for this profile only.

Clash includes [Mihomo v1.19.35 by MetaCubeX](https://github.com/MetaCubeX/mihomo/tree/v1.19.35) under GNU GPL version 3. See `licenses/` in the package for terms and credits, and [each release](https://github.com/Sid9017/gizlet-clash/releases) for corresponding source and build instructions.
