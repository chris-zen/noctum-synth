#!/usr/bin/env python3
"""Wi-Fi setup for the Orange Pi's single radio.

With no saved network the radio is a hotspot and this serves the setup page on
it. Once joined to a network the page is served on the board's address there,
behind the setup password, so that another network can be chosen at any time.
"""

import contextlib
import hmac
from hashlib import pbkdf2_hmac
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import time


WLAN = "wlan0"
ADDRESS = "192.168.53.1"
RUN = Path("/run/noctum-wifi")
PIDFILE = Path("/run/noctum-wifi-setup.pid")
SAVED = Path("/data/config/wpa_supplicant.conf")
SETUP_PASSWORD = SAVED.with_name("noctum-setup-passphrase")
CTRL = RUN / "wpa"
PAGE = Path(__file__).with_name("index.html")
WPA_HEADER = f"ctrl_interface={CTRL}\nupdate_config=0\n"
WPA_ESCAPES = re.compile(rb'\\(x[0-9a-fA-F]{2}|[\\"nret])')


def command(*args, **kwargs):
    return subprocess.run(
        args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=5, **kwargs
    )


def log(message):
    command("logger", "-t", "noctum-wifi", message)


@contextlib.contextmanager
def process(*args, output=subprocess.DEVNULL):
    with subprocess.Popen(args, stdout=output, stderr=subprocess.STDOUT) as child:
        try:
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    child.kill()


def wpa(*args):
    return command("wpa_cli", "-p", str(CTRL), "-i", WLAN, *args).stdout


@contextlib.contextmanager
def station(config):
    command("ip", "addr", "flush", "dev", WLAN)
    command("ip", "link", "set", WLAN, "up", check=True)
    with process(
        "wpa_supplicant", "-i", WLAN, "-D", "nl80211", "-O", str(CTRL), "-c", str(config)
    ) as supplicant:
        yield supplicant


def scan_networks():
    scan_config = RUN / "scan.conf"
    scan_config.write_text(WPA_HEADER)
    with station(scan_config):
        for _ in range(10):
            if wpa("scan").strip() == b"OK":
                break
            time.sleep(0.5)
        else:
            return {}
        for _ in range(14):
            results = wpa("scan_results").splitlines()[1:]
            if results:
                break
            time.sleep(0.5)

    return parse_scan(results)


def scan_live():
    """The networks around, scanned while the board is joined to one."""
    for _ in range(10):
        if wpa("scan").strip() == b"OK":
            break
        time.sleep(0.5)
    else:
        return {}
    time.sleep(3)
    for _ in range(6):
        results = wpa("scan_results").splitlines()[1:]
        if results:
            return parse_scan(results)
        time.sleep(1)
    return {}


def parse_scan(results):
    networks = {}
    escapes = {b"n": b"\n", b"r": b"\r", b"e": b"\x1b", b"t": b"\t"}
    for row in results:
        fields = row.split(b"\t", 4)
        if len(fields) != 5:
            continue
        _, _, signal_level, flags, name = fields
        ssid = WPA_ESCAPES.sub(
            lambda m: bytes.fromhex(m[1][1:].decode()) if m[1].startswith(b"x") else escapes.get(m[1], m[1]),
            name,
        )
        if not 1 <= len(ssid) <= 32:
            continue
        if b"-PSK" in flags:
            security = "WPA-Personal"
        elif any(flag in flags for flag in (b"WPA", b"RSN", b"WEP", b"OWE", b"SAE", b"PRIVACY")):
            security = "Unsupported"
        else:
            security = "Open"
        try:
            level = int(signal_level)
        except ValueError:
            continue
        network_id = ssid.hex() + ":" + security
        if network_id not in networks or networks[network_id]["signal"] < level:
            networks[network_id] = {
                "id": network_id,
                "name": ssid.decode(errors="replace"),
                "security": security,
                "signal": level,
            }
    return networks


def new_config(network, password):
    ssid = bytes.fromhex(network["id"].partition(":")[0])
    if network["security"] == "Open":
        settings = "key_mgmt=NONE"
    elif network["security"] == "WPA-Personal":
        if not isinstance(password, str):
            raise ValueError("Enter this network's Wi-Fi password.")
        if re.fullmatch(r"[a-fA-F0-9]{64}", password):
            psk = password.lower()
        elif re.fullmatch(r"[ -~]{8,63}", password):
            psk = pbkdf2_hmac("sha1", password.encode(), ssid, 4096, 32).hex()
        else:
            raise ValueError("Use 8–63 printable characters or a 64-digit hexadecimal key.")
        settings = f"key_mgmt=WPA-PSK\n\tpsk={psk}"
    else:
        raise ValueError("This network's security type is unsupported.")
    return f"{WPA_HEADER}\nnetwork={{\n\tssid={ssid.hex()}\n\t{settings}\n}}\n"


def save(path, contents, *, keep_existing=False):
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=f".{path.name}.", delete=False) as file:
        staging = Path(file.name)
        try:
            file.write(contents)
            file.flush()
            os.fsync(file.fileno())
            if keep_existing:
                # The setup service and the local display command can run concurrently.
                with contextlib.suppress(FileExistsError):
                    os.link(staging, path)
            else:
                staging.replace(path)
        finally:
            staging.unlink(missing_ok=True)


def setup_credentials():
    if not os.path.ismount("/data"):
        raise RuntimeError("The /data partition is unavailable")
    mac = Path(f"/sys/class/net/{WLAN}/address").read_text().strip().replace(":", "")
    if not re.fullmatch(r"[a-fA-F0-9]{12}", mac) or int(mac, 16) == 0:
        raise RuntimeError("The Wi-Fi MAC address is unavailable")
    if not SETUP_PASSWORD.is_file():
        save(SETUP_PASSWORD, (secrets.token_urlsafe(15) + "\n").encode(), keep_existing=True)
    password = SETUP_PASSWORD.read_text().strip()
    if not re.fullmatch(r"[a-zA-Z0-9_-]{20}", password):
        raise RuntimeError("The saved setup password is invalid")
    return f"Noctum Setup {mac[-6:].upper()}", password


def show_code(args):
    if args not in ([], ["--text"], ["--payload"]):
        print("Usage: noctum-wifi-setup-code [--text | --payload]", file=sys.stderr)
        return 2
    try:
        ssid, password = setup_credentials()
        payload = f"WIFI:T:WPA;S:{ssid};P:{password};;"
        if args == ["--text"]:
            print(f"Network: {ssid}\nPassword: {password}\nSetup: http://{ADDRESS}")
        elif args == ["--payload"]:
            print(payload)
        else:
            subprocess.run(
                ["qrencode", "-t", "ANSIUTF8"], input=payload.encode(), check=True, timeout=5
            )
            print(f"Scan to join {ssid}, then open http://{ADDRESS}")
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"Wi-Fi setup code unavailable: {error}", file=sys.stderr)
        return 1
    return 0


def wlan_addresses():
    """The IPv4 addresses the board has on the Wi-Fi."""
    rows = command("ip", "-4", "-o", "addr", "show", "dev", WLAN).stdout.decode(errors="replace")
    return {match[1] for match in re.finditer(r"inet (\d+\.\d+\.\d+\.\d+)/", rows)}


def connect(config, ssid, password, persist=False, message=""):
    """Joins the network of `config` and serves the setup page while it lasts.

    Returns whether the network was joined and, if the person chose another
    one meanwhile, the configuration for it.
    """
    with station(config) as supplicant:
        for _ in range(25):
            if b"wpa_state=COMPLETED" in wpa("status").splitlines():
                break
            time.sleep(1)
        else:
            return False, None
        with process("udhcpc", "-f", "-n", "-i", WLAN, "-t", "4", "-T", "3") as dhcp:
            for _ in range(15):
                if b"inet " in command("ip", "-4", "addr", "show", "dev", WLAN).stdout:
                    break
                if dhcp.poll() is not None:
                    return False, None
                time.sleep(1)
            else:
                return False, None
            if persist:
                save(SAVED, config.read_bytes())
                config.unlink()
            log("Wi-Fi connected")
            # Keep the station and DHCP renewal processes running.
            return True, serve_station((supplicant, dhcp), password, message)


class Portal(HTTPServer):
    def __init__(self, address, handler, password=None):
        super().__init__(address, handler)
        self.password = password
        self.networks = {}
        self.message = ""
        self.selection = None

    def server_bind(self):
        self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_BINDTODEVICE, WLAN.encode() + b"\0")
        super().server_bind()

    def get_request(self):
        connection, address = super().get_request()
        connection.settimeout(4)
        return connection, address

    def hosts(self):
        """The addresses a browser may use for this page."""
        return wlan_addresses() if self.password is not None else {ADDRESS}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, status, content, mime="application/json"):
        if mime == "application/json":
            content = json.dumps(content).encode()
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(content)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.end_headers()
        self.wfile.write(content)

    def host(self):
        """The address the browser used, if it is one of ours."""
        host = self.headers.get("Host", "")
        return host if host in self.server.hosts() else None

    def authorized(self):
        """On the hotspot the Wi-Fi password was the proof. On a network the
        setup password is, and a wrong one waits a second before it is told."""
        if self.server.password is None:
            return True
        given = self.headers.get("X-Setup-Password", "")
        if hmac.compare_digest(given.encode(), self.server.password.encode()):
            return True
        time.sleep(1)
        self.reply(401, {"error": "Wrong setup password."})
        return False

    def do_GET(self):
        host = self.host()
        if host is None and self.server.password is not None:
            self.reply(421, {"error": "Open the page by Noctum's address."})
        elif host is None:
            # Android's HTTP connectivity probe expects 204 on an internet connection.
            self.send_response(302)
            self.send_header("Location", f"http://{ADDRESS}/")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif self.path == "/":
            self.reply(200, PAGE.read_bytes(), "text/html; charset=utf-8")
        elif self.path == "/api/mode":
            self.reply(200, {"locked": self.server.password is not None})
        elif self.path == "/api/networks":
            if not self.authorized():
                return
            if self.server.password is not None:
                # Joined to a network: scan the air now.
                self.server.networks = scan_live()
            self.reply(200, {
                "networks": sorted(self.server.networks.values(), key=lambda network: -network["signal"]),
                "message": self.server.message,
            })
        else:
            self.reply(404, {"error": "Page not found."})

    def do_POST(self):
        host = self.host()
        if host is None or self.headers.get("Origin") != f"http://{host}":
            self.reply(403, {"error": "Open the local setup address directly."})
            return
        if self.path != "/api/connect":
            self.reply(404, {"error": "Page not found."})
            return
        if not self.authorized():
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= 2048 or self.headers.get_content_type() != "application/json":
                raise ValueError("Invalid setup request.")
            payload = json.loads(self.rfile.read(length))
            if not isinstance(payload, dict) or not isinstance(payload.get("id"), str):
                raise ValueError("Choose a Wi-Fi network.")
            network = self.server.networks.get(payload["id"])
            if network is None:
                raise ValueError("Choose a Wi-Fi network from the list.")
            config = new_config(network, payload.get("password"))
        except (json.JSONDecodeError, UnicodeError):
            self.reply(400, {"error": "Invalid setup request."})
            return
        except ValueError as error:
            self.reply(400, {"error": str(error)})
            return
        self.reply(202, {"message": "Noctum is trying to join your Wi-Fi."})
        self.server.selection = config


def serve_station(children, password, message):
    """Serves the setup page on the board's address while it stays joined.

    Returns the configuration of another network if one is chosen, or `None`
    when the connection is lost.
    """
    with Portal(("", 80), Handler, password) as server:
        server.timeout = 1
        server.message = message
        while server.selection is None and all(child.poll() is None for child in children):
            server.handle_request()
        if server.selection is not None:
            # Let the browser receive the response before the radio switches networks.
            time.sleep(1)
        return server.selection


def serve_setup(networks, message, ssid, password):
    psk = pbkdf2_hmac("sha1", password.encode(), ssid.encode(), 4096, 32).hex()
    ap = RUN / "hostapd.conf"
    ap.write_text(
        f"interface={WLAN}\ndriver=nl80211\nssid={ssid}\nwpa_psk={psk}\n"
        "hw_mode=g\nchannel=6\nwpa=2\nwpa_key_mgmt=WPA-PSK\nrsn_pairwise=CCMP\n"
        "ap_isolate=1\n"
    )
    dhcp = RUN / "udhcpd.conf"
    dhcp.write_text(
        f"interface {WLAN}\nstart 192.168.53.2\nend 192.168.53.20\n"
        f"option router {ADDRESS}\noption dns {ADDRESS}\n"
        f"option subnet 255.255.255.0\nlease_file {RUN}/leases\npidfile {RUN}/udhcpd.pid\n"
    )
    (RUN / "leases").touch()
    rules = f"""
table inet noctum_setup {{
    chain input {{
        type filter hook input priority -10;
        iifname "{WLAN}" udp dport 67 accept
        iifname "{WLAN}" ip daddr {ADDRESS} udp dport 53 accept
        iifname "{WLAN}" ip daddr {ADDRESS} tcp dport 53 accept
        iifname "{WLAN}" ip daddr {ADDRESS} tcp dport 80 accept
        iifname "{WLAN}" drop
    }}
    chain forward {{
        type filter hook forward priority -10;
        iifname "{WLAN}" drop
        oifname "{WLAN}" drop
    }}
}}
"""
    command("nft", "delete", "table", "inet", "noctum_setup")
    command("nft", "-f", "-", input=rules.encode(), check=True)
    try:
        command("ip", "addr", "flush", "dev", WLAN)
        command("ip", "addr", "add", f"{ADDRESS}/24", "dev", WLAN, check=True)
        with (
            (RUN / "hostapd.log").open("w") as ap_log,
            (RUN / "dnsmasq.log").open("w") as dns_log,
            process("hostapd", str(ap), output=ap_log) as hotspot,
            process("udhcpd", "-f", str(dhcp)) as dhcpd,
            process(
                "dnsmasq", "--keep-in-foreground", "--conf-file=/dev/null",
                f"--interface={WLAN}", "--except-interface=lo", "--bind-interfaces",
                f"--listen-address={ADDRESS}", "--no-resolv", "--no-hosts",
                "--local=/#/", f"--address=/#/{ADDRESS}", f"--pid-file={RUN}/dnsmasq.pid",
                output=dns_log,
            ) as dns,
        ):
            with Portal((ADDRESS, 80), Handler) as server:
                server.timeout = 1
                server.networks = networks
                server.message = message
                log("WPA2 Wi-Fi setup hotspot starting")
                while server.selection is None and all(
                    child.poll() is None for child in (hotspot, dhcpd, dns)
                ):
                    server.handle_request()
                if server.selection is None:
                    raise RuntimeError("The setup hotspot, DHCP server, or DNS server stopped")
                # Let the browser receive the response before the radio switches modes.
                time.sleep(1)
                return server.selection
    finally:
        command("ip", "addr", "flush", "dev", WLAN)
        command("ip", "link", "set", WLAN, "down")
        command("nft", "delete", "table", "inet", "noctum_setup")
        ap.unlink(missing_ok=True)


def main():
    os.umask(0o077)
    if not os.path.ismount("/data"):
        raise RuntimeError("The /data partition is unavailable")
    RUN.mkdir(mode=0o700, exist_ok=True)
    command("modprobe", "uwe5622_bsp_sdio", check=True)
    command("modprobe", "sprdwl_ng", check=True)
    for _ in range(25):
        if Path(f"/sys/class/net/{WLAN}").exists():
            break
        time.sleep(0.2)
    else:
        raise RuntimeError(f"{WLAN} did not appear")
    ssid, password = setup_credentials()
    supervise(ssid, password)


def supervise(ssid, password):
    """Keeps the board on a network, and offers the setup page whenever it is
    on none or the person asks for another."""
    candidate = RUN / "candidate.conf"
    config, persist, message = (SAVED if SAVED.is_file() else None), False, ""
    while True:
        if config is None:
            candidate.write_text(serve_setup(scan_networks(), message, ssid, password))
            config, persist, message = candidate, True, ""
        try:
            joined, chosen = connect(config, ssid, password, persist, message)
        finally:
            candidate.unlink(missing_ok=True)
        if chosen is not None:
            # Another network was chosen from the page while joined to this one.
            candidate.write_text(chosen)
            config, persist, message = candidate, True, ""
        elif joined:
            # The connection was lost: try the saved network again before giving up.
            time.sleep(5)
            config, persist, message = (SAVED if SAVED.is_file() else None), False, ""
        elif config is candidate:
            message = "Noctum couldn't join that network or get an IP address. Try again."
            # Stay on the network it had, if it had one; otherwise offer the hotspot again.
            config, persist = (SAVED if SAVED.is_file() else None), False
        else:
            config, persist, message = None, False, ""


if __name__ == "__main__":
    if sys.argv[1:2] == ["--code"]:
        raise SystemExit(show_code(sys.argv[2:]))

    def stop(*_):
        raise SystemExit

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    try:
        main()
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        log(f"Wi-Fi setup stopped: {error}")
        raise SystemExit(1)
    finally:
        PIDFILE.unlink(missing_ok=True)
