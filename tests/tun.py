"""Exercise the packaged service in the disposable network namespace from tun-container.sh."""
import hashlib
import json
import os
from pathlib import Path
import signal
import select
import socket
import ssl
import struct
import subprocess
import threading
import time

ROOT = Path('/work')
STATE = ROOT / 'state'
RUN = ROOT / 'run'
DEV = 'gzlclash0'
UID = 20001
VERS = '1' * 32
V4 = '203.0.113.19'
V6 = '2001:db8:44::19'


def run(*args):
    return subprocess.check_output(args, text=True, timeout=8).strip()


def ip(*args):
    return run('ip', *args)


def wait_for(probe, timeout=12):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            if probe():
                return
        except (FileNotFoundError, ConnectionRefusedError, ConnectionResetError):
            pass
        time.sleep(.05)
    raise AssertionError('timeout waiting for ' + str(probe))


def read(s, n):
    data = b''
    while len(data) < n:
        chunk = s.recv(n - len(data))
        if not chunk:
            raise EOFError('unexpected connection close')
        data += chunk
    return data


def rpc(request, expect_error=False):
    packet = json.dumps(request).encode()
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(30)
        s.connect(str(RUN / 's.sock'))
        s.sendall(struct.pack('!I', len(packet)) + packet)
        reply = json.loads(read(s, struct.unpack('!I', read(s, 4))[0]))
    if expect_error:
        assert 'Err' in reply, (request, reply)
        return reply['Err']
    assert 'Ok' in reply, (request, reply)
    return reply['Ok']


def snapshot():
    return [(flag, ip(flag, 'rule', 'show'), ip(flag, 'route', 'show', 'table', 'all'))
            for flag in ('-4', '-6')]


def route(addr, uid, *args):
    return json.loads(ip('-j', 'route', 'get', addr, 'uid', str(uid), *args))[0]['dev']


def serve_proxy():
    # A minimal synthetic SOCKS endpoint. It never opens an outbound connection.
    listener = socket.socket()
    listener.bind(('127.0.0.1', 10999))
    listener.listen()
    requests = []

    def respond(conn):
        with conn:
            conn.settimeout(4)
            assert read(conn, 3) == b'\x05\x01\x00'
            conn.sendall(b'\x05\x00')
            header = read(conn, 4)
            assert header[:3] == b'\x05\x01\x00', header
            if header[3] == 3:
                address = read(conn, read(conn, 1)[0]).decode('ascii')
            else:
                family, length = {1: (socket.AF_INET, 4), 4: (socket.AF_INET6, 16)}[header[3]]
                address = socket.inet_ntop(family, read(conn, length))
            port = int.from_bytes(read(conn, 2), 'big')
            requests.append((address, port))
            conn.sendall(b'\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x50')
            if port == 443:
                # Read the generated TLS ClientHello record, without a remote TLS endpoint.
                header = read(conn, 5)
                assert header[0] == 22
                assert b'page.example' in read(conn, int.from_bytes(header[3:], 'big'))
            else:
                assert read(conn, 5) == b'probe'
            conn.sendall(b'via-mihomo')

    def server():
        while True:
            thread = threading.Thread(target=respond, args=(listener.accept()[0],), daemon=True)
            thread.start()

    threading.Thread(target=server, daemon=True).start()
    return requests


def tcp_probe(address, requests):
    with socket.create_connection((address, 8080), timeout=5) as s:
        s.sendall(b'probe')
        assert read(s, 10) == b'via-mihomo'
    assert (address, 8080) in requests


def https_hostname_probe(requests):
    # Simulate a browser using a LAN resolver: no DNS request went through
    # Mihomo. The proxy should see the requested hostname, not the stale IP.
    outgoing = ssl.MemoryBIO()
    client = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT).wrap_bio(
        ssl.MemoryBIO(), outgoing, server_hostname='page.example')
    try:
        client.do_handshake()
    except ssl.SSLWantReadError:
        pass
    with socket.create_connection((V4, 443), timeout=5) as conn:
        conn.sendall(outgoing.read())
        assert read(conn, 10) == b'via-mihomo'
    assert requests[-1] == ('page.example', 443), requests[-1]


STUB = '127.0.0.53'
GATEWAY = '172.17.0.1'
ORIGINAL = '192.0.2.77'


def system_dns():
    # Emulate the system stub and its secondary proxy socket, including the
    # Wi-Fi answer that should only be visible outside the takeover.
    def answer(packet):
        question = packet[12:packet.index(b'\x00', 12) + 5]
        return (packet[:2] + bytes.fromhex('81800001000100000000') + question +
                bytes.fromhex('c00c00010001000000000004') + socket.inet_aton(ORIGINAL))

    def serve(sock, tcp):
        while True:
            if tcp:
                conn, _ = sock.accept()
                with conn:
                    packet = read(conn, int.from_bytes(read(conn, 2), 'big'))
                    response = answer(packet)
                    conn.sendall(len(response).to_bytes(2, 'big') + response)
            else:
                packet, peer = sock.recvfrom(4096)
                sock.sendto(answer(packet), peer)

    for addr in (STUB, '127.0.0.54'):
        for tcp in (False, True):
            sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM if tcp else socket.SOCK_DGRAM)
            sock.bind((addr, 53))
            if tcp:
                sock.listen()
            threading.Thread(target=serve, args=(sock, tcp), daemon=True).start()


def dns_probe(addr, fake=True):
    packet = bytes.fromhex('cafe01000001000000000000') + b'\x05probe\x07example\x00\x00\x01\x00\x01'
    for kind in (socket.SOCK_DGRAM, socket.SOCK_STREAM):
        with socket.socket(socket.AF_INET6 if ':' in addr else socket.AF_INET, kind) as sock:
            sock.settimeout(4)
            sock.connect((addr, 53))
            if kind == socket.SOCK_STREAM:
                sock.sendall(len(packet).to_bytes(2, 'big') + packet)
                response = read(sock, int.from_bytes(read(sock, 2), 'big'))
            else:
                sock.send(packet)
                response = sock.recv(2048)
            assert response[:2] == packet[:2] and response[6:8] == b'\x00\x01', (addr, kind)
            if fake:
                assert response[-4:-2] == bytes([198, 18]), (addr, kind)
            else:
                assert response[-4:] == socket.inet_aton(ORIGINAL), (addr, kind)


def app_lookup(name, fake):
    output = run('setpriv', '--reuid=20002', '--regid=20002', '--clear-groups',
                 'getent', 'ahostsv4', name)
    address = output.split()[0]
    assert address.startswith('198.18.') if fake else address == ORIGINAL, (address, name)
    return address


def profile():
    data = b'''mixed-port: 17890
mode: rule
allow-lan: false
bind-address: 127.0.0.1
ipv6: true
dns:
  enable: true
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  nameserver: [127.0.0.1:1153]
proxies:
  - {name: test, type: socks5, server: 127.0.0.1, port: 10999}
rules: ["MATCH,test"]
tun: {enable: false}
'''
    version = STATE / 'versions' / VERS
    version.mkdir(parents=True)
    RUN.mkdir()
    for name in ('original.yaml', 'runtime.yaml'):
        (version / name).write_bytes(data)
    (STATE / 'config.yaml').write_bytes(data)
    digest = hashlib.sha256(data).hexdigest()
    (version / 'metadata.json').write_text(json.dumps(dict(digest=digest, runtime_digest=digest,
        manual=False, ports=[17890], mode='rule')))
    # Exercise migration of a pre-TUN profile with no toggle field.
    slot = dict(id=VERS, mode='rule', selected={}, groups=[])
    (STATE / 'current.json').write_text(json.dumps(dict(current=slot, previous=None)))
    for path in [STATE, RUN, *STATE.rglob('*')]:
        path.chmod(0o700 if path.is_dir() else 0o600)
        os.chown(path, UID, UID)


def launch():
    caps = ['--inh-caps=+net_admin','--ambient-caps=+net_admin','--bounding-set=-all,+net_admin']
    proc = subprocess.Popen(['setpriv', '--reuid=20001','--regid=20001','--clear-groups', *caps, '/opt/bin/clash-service'],
        env=dict(os.environ, GIZLET_SERVICE_DIR='/opt', GIZLET_SERVICE_ID='io.github.sid9017.gizlet-clash',
                 GIZLET_STATE_DIR=str(STATE), GIZLET_RUNTIME_DIR=str(RUN)))
    wait_for(lambda: rpc('Status')['running'])
    return proc


def start_ssh():
    # Temporary host/client keys live only in this container's private tmpfs.
    Path('/run/sshd').mkdir(mode=0o755, exist_ok=True)
    for key in ['host', 'client']:
        run('ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', str(ROOT / key))
    (ROOT / 'hosts').write_text('192.0.2.8 ' + (ROOT / 'host.pub').read_text())
    sshd = subprocess.Popen(['/usr/sbin/sshd', '-D', '-e', '-f', '/dev/null',
        '-h', '/work/host', '-o', 'ListenAddress=192.0.2.8', '-o', 'UsePAM=yes',
        '-o', 'AuthorizedKeysFile=/work/client.pub', '-o', 'AuthenticationMethods=publickey',
        '-o', 'PermitRootLogin=prohibit-password', '-o', 'LogLevel=ERROR'])
    wait_for(lambda: '192.0.2.8:22' in run('ss', '-ltn'))
    ssh = subprocess.Popen(['ssh','-T','-F','/dev/null','-o','BatchMode=yes',
        '-o','StrictHostKeyChecking=yes','-o','UserKnownHostsFile=/work/hosts',
        '-o','IdentitiesOnly=yes','-i','/work/client','root@192.0.2.8','cat'],
        stdin=subprocess.PIPE,stdout=subprocess.PIPE)
    check_ssh(ssh)
    return sshd,ssh


def check_ssh(ssh):
    marker = (str(time.monotonic_ns())+'\n').encode()
    ssh.stdin.write(marker)
    ssh.stdin.flush()
    assert select.select([ssh.stdout], [], [], 5)[0] and ssh.stdout.readline()==marker, 'lost SSH session'


def child_pid(proc, name):
    children = Path(f'/proc/{proc.pid}/task/{proc.pid}/children').read_text().split()
    return next(int(pid) for pid in children if Path('/proc',pid,'comm').read_text().strip() == name)


def healthy_local():
    # A SIGKILL may arrive between the supervisor's child check and its
    # first status RPC. Wait for it to withdraw both links before asking.
    if any(Path('/sys/class/net', name).exists() for name in [DEV, 'gzldns0']):
        return False
    status = rpc('Status')
    return status['running'] and not status['tun'] and status['fault'] == 'Network'


def check_cleanup(before):
    wait_for(lambda: not Path('/sys/class/net',DEV).exists() and snapshot()==before)
    assert not Path('/sys/class/net/gzldns0').exists()
    app_lookup('probe.example', False)
    dns_probe(STUB, False)


def main():
    assert Path('/.dockerenv').exists() and os.getuid() == 0
    assert socket.if_nameindex() == [(1, 'lo')], 'refusing any shared or external network'
    os.umask(0o077)
    # OpenSSH StrictModes rejects public keys beneath the default 1777 tmpfs.
    ROOT.chmod(0o711)
    ip('link','add','eth0','type','dummy')
    ip('link','set','eth0','up')
    ip('addr','add','192.0.2.8/24','dev','eth0')
    ip('route','add','default','via','192.0.2.1')
    ip('-6','addr','add','2001:db8:abcd::2/64','dev','eth0','nodad')
    ip('-6','route','add','default','via','2001:db8:abcd::1')
    original_dns = Path('/etc/resolv.conf').read_bytes()
    assert b'nameserver 127.0.0.53' in original_dns
    system_dns()
    app_lookup('probe.example', False)
    dns_probe(STUB, False)
    sshd,ssh = start_ssh()
    profile()
    requests = serve_proxy()
    proc = launch()
    base = snapshot()
    assert not rpc('Status')['tun'] and rpc('Status')['tun_available']
    assert rpc({'Tun': True})['tun']
    for dst in [V4, V6]:
        assert route(dst, 0) == DEV
        assert route(dst, UID) == 'eth0'
        for port in ['sport', 'dport']:
            assert route(dst, 0, 'ipproto','6',port,'22') == 'eth0'
        tcp_probe(dst, requests)
    for dest in ['192.0.2.4','10.0.0.7','192.168.4.3','2001:db8:abcd::7','fd05::1']:
        assert route(dest, 0) == 'eth0', dest
    https_hostname_probe(requests)
    print('PASS HTTPS via TUN after a LAN DNS answer: upstream received the TLS hostname')
    for addr in [STUB, GATEWAY, '192.0.2.1', V4, 'fd00::53', V6]:
        dns_probe(addr)
    for proto in ['6', '17']:
        args = ('ipproto', proto, 'dport', '53')
        assert route(GATEWAY, 20002, *args) == DEV
        assert route(GATEWAY, UID, *args) == 'eth0'
        assert route('127.0.0.1', 20002, *args) == 'lo'
    addr = app_lookup('probe.example', True)
    with socket.create_connection((addr, 8080), timeout=4) as conn:
        conn.sendall(b'probe')
        assert read(conn, 10) == b'via-mihomo'
    assert requests[-1] == ('probe.example', 8080)
    app_lookup('printer.lan', False)
    print('PASS system stub, client lookup to proxied hostname, LAN exception and dual-stack TCP/UDP DNS')
    check_ssh(ssh)
    core_pid = child_pid(proc, 'mihomo')
    assert 'CapEff:\t0000000000000000' in Path(f'/proc/{core_pid}/status').read_text()
    print('PASS dual-stack TCP via synthetic SOCKS, UDP DNS, LAN, SSH and service UID exclusions')
    assert not rpc({'Tun':False})['tun']
    check_cleanup(base)
    print('PASS toggle off restores DNS, both route tables and all policy rules')
    ip('link', 'add', 'gzldns0', 'type', 'dummy')
    collision = snapshot()
    assert rpc({'Tun': True}, expect_error=True) == 'Network'
    assert snapshot() == collision and rpc('Status')['running']
    app_lookup('probe.example', False)
    ip('link', 'del', 'gzldns0')
    check_cleanup(base)
    print('PASS occupied DNS interface cancels startup without modifying the resolver')
    check_ssh(ssh)
    # An unrelated policy must not be overwritten or deleted on error.
    ip('rule','add','pref','31006','to','10.24.0.0/16','lookup','main')
    collision = snapshot()
    assert rpc({'Tun':True}, expect_error=True)=='Network'
    assert snapshot() == collision and rpc('Status')['running']
    ip('rule','del','pref','31006','to','10.24.0.0/16','lookup','main')
    assert snapshot() == base
    print('PASS unrelated policy preserved on conflict')
    assert rpc({'Tun':True})['tun']
    os.kill(child_pid(proc,'mihomo'),signal.SIGKILL)
    wait_for(healthy_local)
    check_cleanup(base)
    check_ssh(ssh)
    print('PASS core SIGKILL restores local mode')
    assert rpc({'Tun':True})['tun']
    os.kill(child_pid(proc,'sh'),signal.SIGKILL)
    wait_for(healthy_local)
    check_cleanup(base)
    check_ssh(ssh)
    print('PASS guard SIGKILL triggers supervisor cleanup')
    assert rpc({'Tun':True})['tun']
    proc.kill()
    assert proc.wait(timeout=8)==-signal.SIGKILL
    check_cleanup(base)
    check_ssh(ssh)
    proc=launch()
    assert rpc('Status')['tun']
    tcp_probe(V4, requests)
    proc.terminate()
    assert proc.wait(timeout=15)==0
    check_cleanup(base)
    proc=launch()
    assert rpc('Status')['tun']
    print('PASS supervisor SIGKILL, SIGTERM, cleanup and preference restore')
    # Wi-Fi handover: the core UID should immediately use the new uplink.
    ip('link','add','wlan1','type','dummy')
    ip('link','set','wlan1','up')
    ip('addr','add','192.168.52.2/24','dev','wlan1')
    ip('route','replace','default','via','192.168.52.1')
    assert route(V4,UID)=='wlan1' and route(V4,0)==DEV
    assert route('192.168.52.10',0)=='wlan1'
    dns_probe('192.168.52.1')
    app_lookup('handover.example', True)
    tcp_probe(V4, requests)
    check_ssh(ssh)
    ip('route','del','default')
    ip('-6','route','del','default','via','2001:db8:abcd::1')
    wait_for(healthy_local)
    assert rpc({'Tun':True},expect_error=True)=='Network'
    ip('link','del','wlan1')
    ip('route','add','default','via','192.0.2.1')
    ip('-6','route','add','default','via','2001:db8:abcd::1')
    check_cleanup(base)
    assert Path('/etc/resolv.conf').read_bytes()==original_dns
    check_ssh(ssh)
    print('PASS uplink change, offline fallback, resolver unchanged and continuous SSH')
    proc.terminate()
    assert proc.wait(timeout=15)==0
    version = STATE / 'versions' / VERS
    data = (version / 'runtime.yaml').read_bytes().replace(b'ipv6: true', b'ipv6: false')
    (version / 'runtime.yaml').write_bytes(data)
    meta = json.loads((version / 'metadata.json').read_text())
    meta['runtime_digest'] = hashlib.sha256(data).hexdigest()
    (version / 'metadata.json').write_text(json.dumps(meta))
    proc = launch()
    assert rpc({'Tun':True})['tun']
    assert route(V4,0)==DEV and route(V6,0)=='eth0'
    assert ip('-6','rule','show')==base[1][1]
    tcp_probe(V4, requests)
    check_ssh(ssh)
    assert not rpc('Stop')['running']
    assert proc.wait(timeout=10)==0
    check_cleanup(base)
    print('PASS ipv6:false preserves IPv6 policy, routes IPv4, and cleans up on Stop')
    # Manual profiles get DNS only at runtime. A user opt-out keeps the stub
    # and direct nameservers reachable even for public addresses.
    for enabled in [True, False]:
        block = b'' if enabled else b'dns: {enable: false}\n'
        profile_data = data[:data.index(b'dns:')] + block + data[data.index(b'proxies:'):]
        (version / 'runtime.yaml').write_bytes(profile_data)
        meta['runtime_digest'] = hashlib.sha256(profile_data).hexdigest()
        (version / 'metadata.json').write_text(json.dumps(meta))
        proc = launch()
        assert rpc({'Tun': True})['tun']
        app_lookup('manual.example', enabled)
        dns_probe(STUB, enabled)
        for addr in (V4, GATEWAY):
            for proto in ('6', '17'):
                assert route(addr, 20002, 'ipproto', proto, 'dport', '53') == (DEV if enabled else 'eth0')
        if enabled:
            ip('link', 'set', 'gzldns0', 'down')
            wait_for(healthy_local)
        assert not rpc('Stop')['running']
        assert proc.wait(timeout=10)==0
        check_cleanup(base)
        assert (version / 'runtime.yaml').read_bytes() == profile_data
    print('PASS automatic DNS, stub link failure, explicit opt-out and unchanged profile')
    ssh.stdin.close()
    assert ssh.wait(timeout=5)==0
    sshd.terminate()
    sshd.wait(timeout=5)


if __name__ == '__main__':
    main()
