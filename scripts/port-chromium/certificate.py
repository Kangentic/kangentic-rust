# The server of the check `certificate` (crates/main/browser/app-window/examples/pane_check/certificate.rs), in the test container.
#
# It makes up a client certificate and puts it into the store that Chromium reads on Linux, which is below HOME. Then it
# serves a page over TLS that asks for a client certificate, and whose title says which one came. The first line it
# prints is the address. It ends when its input does.
import ctypes
import http.server
import os
import pathlib
import ssl
import subprocess
import sys
import tempfile
import threading

USER = 'Made-up user'


class SecItem(ctypes.Structure):
    _fields_ = [('type', ctypes.c_int), ('data', ctypes.c_char_p), ('length', ctypes.c_uint)]


def item(data):
    return ctypes.byref(SecItem(0, data, len(data)))


def openssl(*words):
    return subprocess.run(['openssl', *words], check=True, capture_output=True).stdout


def make(folder, name, *extensions, issuer=None):
    settings = folder / 'openssl.cnf'
    settings.write_text('[req]\ndistinguished_name = name\n[name]\n')
    words = ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-config', str(settings), '-subj', f'/CN={name}']
    file = folder / name.replace(' ', '-')
    words += ['-keyout', f'{file}.key', '-out', f'{file}.pem']
    for extension in extensions:
        words += ['-addext', extension]
    if issuer:
        words += ['-CA', f'{issuer}.pem', '-CAkey', f'{issuer}.key']
    openssl(*words)
    return file


def keep(client):
    """Puts the certificate and its key into the store, as `certutil` and `pk12util` would."""
    store = pathlib.Path.home() / '.pki' / 'nssdb'
    if store.parent.exists():
        sys.exit(f'{store.parent} is there already. This wants a HOME of its own')
    store.mkdir(parents=True, mode=0o700)
    key = openssl('pkcs8', '-topk8', '-nocrypt', '-in', f'{client}.key', '-outform', 'DER')
    certificate = openssl('x509', '-in', f'{client}.pem', '-outform', 'DER')
    # The store finds the key of a certificate by this number.
    modulus = openssl('x509', '-in', f'{client}.pem', '-noout', '-modulus').decode().strip().partition('=')[2]

    nss = ctypes.CDLL('libnss3.so')
    nss.PK11_GetInternalKeySlot.restype = ctypes.c_void_p
    nss.PORT_GetError.restype = ctypes.c_int
    nss.PK11_InitPin.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
    nss.PK11_ImportDERPrivateKeyInfo.argtypes = [
        ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p,
        ctypes.c_int, ctypes.c_int, ctypes.c_uint, ctypes.c_void_p,
    ]
    nss.PK11_ImportDERCert.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ulong, ctypes.c_char_p, ctypes.c_int]
    nss.PK11_FreeSlot.argtypes = [ctypes.c_void_p]

    def done(step, status):
        if status != 0:
            sys.exit(f'{step}: NSS error {nss.PORT_GetError()}')

    done('open the store', nss.NSS_InitReadWrite(f'sql:{store}'.encode()))
    slot = nss.PK11_GetInternalKeySlot()
    done('set no password', nss.PK11_InitPin(slot, None, b''))
    every_use = 0xFF
    name = USER.encode()
    done('import the key', nss.PK11_ImportDERPrivateKeyInfo(
        slot, item(key), item(name), item(bytes.fromhex(modulus)), 1, 1, every_use, None))
    done('import the certificate', nss.PK11_ImportDERCert(slot, item(certificate), 0, name, 0))
    nss.PK11_FreeSlot(slot)
    done('close the store', nss.NSS_Shutdown())


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        subject = (self.connection.getpeercert() or {}).get('subject', ())
        names = [value for part in subject for key, value in part if key == 'commonName']
        body = f'<title>{names[0] if names else "no certificate"}</title><p>{self.path}</p>'.encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Server(http.server.ThreadingHTTPServer):
    # The browser breaks a connection off when it has to ask first.
    def handle_error(self, *_):
        pass


with tempfile.TemporaryDirectory() as made:
    folder = pathlib.Path(made)
    authority = make(folder, 'authority', 'basicConstraints=critical,CA:TRUE')
    client = make(folder, USER, 'extendedKeyUsage=clientAuth', 'keyUsage=digitalSignature', issuer=authority)
    own = make(folder, 'server', 'subjectAltName=DNS:localhost,IP:127.0.0.1')
    keep(client)

    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(f'{own}.pem', f'{own}.key')
    context.load_verify_locations(f'{authority}.pem')
    context.verify_mode = ssl.CERT_OPTIONAL
    server = Server(('127.0.0.1', 0), Page)
    # Each connection shakes hands on its own thread, so one that waits holds up no other.
    server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print(f'https://127.0.0.1:{server.server_address[1]}/', flush=True)
    sys.stdin.read()
