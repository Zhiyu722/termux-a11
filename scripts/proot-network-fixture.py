"""Executed by test-proot-guest.py inside its isolated real PRoot fixture.

No Internet access: a local UDP DNS server answers only a reserved test domain.
Requires permission to bind port 53 (the CI invokes the fixture with sudo).
"""
import socket
import struct
import threading

for executable in ['/usr/bin/getent']:
    copy_file(executable)
    for token in subprocess.check_output(['ldd', executable], text=True).split():
        if token.startswith('/'):
            copy_file(token)
# glibc 2.34+ has NSS files/dns in libc; also support runners with older glibc.
for pattern in ['lib/*/libnss_dns.so.2', 'lib/*/libnss_files.so.2']:
    for library in Path('/').glob(pattern):
        copy_file(str(library))
(rootfs / 'etc').mkdir(exist_ok=True)
(rootfs / 'etc/nsswitch.conf').write_text('hosts: files dns\n')
(rootfs / 'etc/hosts').write_text('127.0.0.1 localhost\n')
resolver = rootfs / 'etc/resolv.conf'
original = 'nameserver 8.8.8.8\nnameserver 8.8.4.4\n'
resolver.write_text(original)
read_resolver = ['/bin/bash', '--noprofile', '--norc', '-c', 'printf "%s" "$(< /etc/resolv.conf)"']
# No snapshot => native configuration remains intact.
result = run(read_resolver)
assert result.returncode == 0 and result.stdout == original.rstrip(), (result.stdout, result.stderr)

route = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
try:
    # connect selects a source address without sending a packet.
    route.connect(('192.0.2.1', 9))
    address = route.getsockname()[0]
finally:
    route.close()
assert not address.startswith('127.'), address
subprocess.run([str(wrapper), '--zhiyu-network-snapshot', address], env=guest_env, check=True)
snapshot = prefix / 'etc/zhiyu/network/resolv.conf'
expected = snapshot.read_text().rstrip()
result = run(read_resolver)
assert result.returncode == 0 and result.stdout == expected, (result.stdout, result.stderr)
assert resolver.read_text() == original, 'Must bind, never rewrite the image resolver'

server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
server.bind((address, 53))
server.settimeout(0.2)
stopped = threading.Event()
queries = []
def answer():
    while not stopped.is_set():
        try:
            packet, peer = server.recvfrom(4096)
        except socket.timeout:
            continue
        except OSError:
            return
        offset = 12
        labels = []
        while offset < len(packet) and packet[offset]:
            length = packet[offset]
            labels.append(packet[offset + 1:offset + 1 + length].decode('ascii'))
            offset += length + 1
        offset += 1
        question = packet[12:offset + 4]
        kind = struct.unpack('!H', packet[offset:offset + 2])[0]
        domain = '.'.join(labels)
        queries.append(domain)
        valid = domain == 'zhiyu-dns-regression.invalid'
        answers = 1 if valid and kind == 1 else 0
        response = packet[:2] + struct.pack('!HHHHH', 0x8180 if valid else 0x8183, 1, answers, 0, 0) + question
        if answers:
            response += b'\xc0\x0c' + struct.pack('!HHIH', 1, 1, 5, 4) + socket.inet_aton('203.0.113.42')
        server.sendto(response, peer)
worker = threading.Thread(target=answer, daemon=True)
worker.start()
try:
    result = run(['/usr/bin/getent', 'ahostsv4', 'zhiyu-dns-regression.invalid'])
    assert result.returncode == 0 and '203.0.113.42' in result.stdout, (result.returncode, result.stdout, result.stderr)
    assert queries and set(queries) == {'zhiyu-dns-regression.invalid'}, queries
finally:
    stopped.set()
    worker.join(timeout=2)
    server.close()

# Missing and absolute stub symlinks need the bridge, with guest path semantics.
resolver.unlink()
result = run(read_resolver)
assert result.returncode == 0 and result.stdout == expected, (result.stdout, result.stderr)
(rootfs / 'run/systemd/resolve').mkdir(parents=True)
(rootfs / 'run/systemd/resolve/stub-resolv.conf').write_text('nameserver 127.0.0.53\n')
resolver.symlink_to('/run/systemd/resolve/stub-resolv.conf')
result = run(read_resolver)
assert result.returncode == 0 and result.stdout == expected, (result.stdout, result.stderr)
resolver.unlink()

# Preserve custom guest settings and an explicit PRoot /etc/resolv.conf bind.
custom = 'nameserver 192.0.2.53\nsearch user.example\n'
resolver.write_text(custom)
result = run(read_resolver)
assert result.returncode == 0 and result.stdout == custom.rstrip(), (result.stdout, result.stderr)
resolver.write_text(original)
custom_host = base / 'user-resolv.conf'
custom_host.write_text(custom)
result = subprocess.run([str(prefix / 'bin/proot'), *proot_args,
    '--bind=' + str(custom_host) + ':/etc/resolv.conf', *read_resolver],
    env=guest_env, cwd=rootfs, text=True, capture_output=True, timeout=30)
assert result.returncode == 0 and result.stdout == custom.rstrip(), (result.stdout, result.stderr)
# New network snapshots take effect on the next lookup; no destructive migration.
subprocess.run([str(wrapper), '--zhiyu-network-snapshot', '198.51.100.53'], env=guest_env, check=True)
result = run(read_resolver)
assert result.returncode == 0 and 'nameserver 198.51.100.53' in result.stdout, (result.stdout, result.stderr)
assert resolver.read_text() == original
print('PASS: real PRoot DNS lookup through managed network resolver, missing file, stub symlink, custom DNS, explicit bind and network refresh')
