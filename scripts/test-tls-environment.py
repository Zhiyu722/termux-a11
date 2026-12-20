#!/usr/bin/env python3
"""Exercise Rust trust exports with real, verified Python HTTPS; no external network."""
import http.server
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading

wrapper = Path(os.environ.get('ZHIYU_TEST_WRAPPER', 'rust/zhiyu-dpkg/target/debug/zhiyu-dpkg')).resolve()
with tempfile.TemporaryDirectory(prefix='zhiyu-tls-') as temporary:
    root = Path(temporary)
    prefix = root / 'com.zhiyu.termux/files/usr'
    tls = prefix / 'etc/tls'
    (tls / 'certs').mkdir(parents=True)
    (tls / 'openssl.cnf').write_text('# isolated test configuration\n')
    def openssl(*args):
        subprocess.run(['openssl', *args], cwd=root, check=True, capture_output=True,
                       env={k: v for k, v in os.environ.items() if k != 'OPENSSL_CONF'})
    openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', 'ca.key',
            '-out', 'ca.pem', '-days', '1', '-subj', '/CN=Zhiyu local test CA',
            '-addext', 'basicConstraints=critical,CA:TRUE',
            '-addext', 'keyUsage=critical,keyCertSign,cRLSign')
    openssl('req', '-new', '-newkey', 'rsa:2048', '-nodes', '-keyout', 'server.key',
            '-out', 'server.csr', '-subj', '/CN=localhost')
    (root / 'extensions').write_text('subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n')
    openssl('x509', '-req', '-in', 'server.csr', '-CA', 'ca.pem', '-CAkey', 'ca.key',
            '-CAcreateserial', '-out', 'server.pem', '-days', '1', '-extfile', 'extensions')
    shutil.copyfile(root / 'ca.pem', tls / 'cert.pem')
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'zhiyu verified TLS')
        def log_message(self, *_):
            pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(root / 'server.pem', root / 'server.key')
    server.socket = context.wrap_socket(server.socket, server_side=True)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    client = r'''
import ssl, sys, urllib.request, urllib.error
context = ssl.create_default_context()
assert context.verify_mode == ssl.CERT_REQUIRED and context.check_hostname
try:
    with urllib.request.build_opener(urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=context)).open(sys.argv[1], timeout=10) as response:
        assert response.read() == b'zhiyu verified TLS'
except urllib.error.URLError as error:
    assert isinstance(error.reason, ssl.SSLCertVerificationError), repr(error)
    assert sys.argv[2] == 'reject', repr(error)
else:
    assert sys.argv[2] == 'accept', 'Certificate validation unexpectedly succeeded'
'''
    # Do not inherit the CI machine's trust overrides or proxy configuration.
    clean = {k: v for k, v in os.environ.items() if k not in
             ('SSL_CERT_FILE', 'SSL_CERT_DIR', 'CURL_CA_BUNDLE', 'OPENSSL_CONF')}
    clean.update(PREFIX=str(prefix), TERMUX_PREFIX=str(prefix))
    url = f'https://localhost:{server.server_port}/'
    def request(environment, expected, address=url, normalize=True):
        exports = subprocess.check_output([str(wrapper), '--zhiyu-print-environment'], env=environment, text=True) if normalize else ''
        subprocess.run(['/bin/sh', '-c', exports + '\nexec "$@"', 'tls-test',
                        sys.executable, '-c', client, address, expected],
                       env=environment, check=True, timeout=20)
    try:
        # Reproduce missing compiled-in trust paths before applying the policy.
        request(dict(clean, SSL_CERT_FILE=str(root / 'missing.pem'), SSL_CERT_DIR=str(tls / 'certs')), 'reject', normalize=False)
        request(clean, 'accept')
        request(clean, 'reject', address=f'https://127.0.0.1:{server.server_port}/')
        request(dict(clean, SSL_CERT_FILE='/data/data/com.termux/files/usr/etc/tls/cert.pem'), 'accept')
        request(dict(clean, SSL_CERT_FILE=str(root / 'ca.pem')), 'accept')
        request(dict(clean, SSL_CERT_FILE=str(root / 'missing.pem'), SSL_CERT_DIR=str(tls / 'certs')), 'reject')
        shutil.copyfile(root / 'ca.pem', tls / 'certs/zhiyu-test-ca.pem')
        openssl('rehash', str(tls / 'certs'))
        request(dict(clean, SSL_CERT_FILE=str(root / 'missing.pem'),
            SSL_CERT_DIR='/nonexistent:/data/data/com.termux/files/usr/etc/tls/certs'), 'accept')
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    print('PASS: real Rust exports + Python HTTPS: private CA, stale prefix, custom CA, untrusted certificate and wrong hostname')
