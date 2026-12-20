"""Checks of the Wi-Fi setup service's web page that need no radio.

Run from the repository root:

    python3 -m unittest discover -s hardware/orange-pi/tests
"""

import http.client
import importlib.util
import json
import threading
import unittest
from pathlib import Path
from unittest import mock

SETUP = (
    Path(__file__).parents[1]
    / "external/board/zero2w/rootfs-overlay/usr/lib/noctum-wifi/setup.py"
)
spec = importlib.util.spec_from_file_location("setup_service", SETUP)
setup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(setup)

PASSWORD = "abcdefghij0123456789"
NETWORK = {"id": "6e6574:WPA-Personal", "name": "net", "security": "WPA-Personal", "signal": -40}


class LoopbackPortal(setup.Portal):
    """The portal without the binding to the radio."""

    def server_bind(self):
        setup.HTTPServer.server_bind(self)


class Page:
    def __init__(self, password=None):
        self.server = LoopbackPortal(("127.0.0.1", 0), setup.Handler, password)
        self.server.timeout = 0.2
        self.server.networks = {NETWORK["id"]: NETWORK}
        self.port = self.server.server_address[1]
        self.running = True
        self.thread = threading.Thread(target=self.serve)
        self.thread.start()

    def serve(self):
        while self.running:
            self.server.handle_request()

    def ask(self, method, path, body=None, headers=None, host=None):
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        headers = dict(headers or {})
        headers["Host"] = host or f"127.0.0.1"
        connection.request(method, path, body, headers)
        response = connection.getresponse()
        data = response.read()
        connection.close()
        return response.status, data

    def close(self):
        self.running = False
        self.thread.join()
        self.server.server_close()


def connect_request(**extra):
    body = json.dumps({"id": NETWORK["id"], "password": "hunter2hunter2"})
    headers = {
        "Content-Type": "application/json",
        "Origin": "http://127.0.0.1",
        **extra,
    }
    return "POST", "/api/connect", body, headers


class StationMode(unittest.TestCase):
    """Joined to a network: the page is behind the setup password."""

    def setUp(self):
        patcher = mock.patch.object(setup, "wlan_addresses", return_value={"127.0.0.1"})
        patcher.start()
        self.addCleanup(patcher.stop)
        scan = mock.patch.object(setup, "scan_live", return_value={NETWORK["id"]: NETWORK})
        self.scan = scan.start()
        self.addCleanup(scan.stop)
        sleep = mock.patch.object(setup.time, "sleep")
        sleep.start()
        self.addCleanup(sleep.stop)
        self.page = Page(PASSWORD)
        self.addCleanup(self.page.close)

    def test_the_page_and_its_mode_are_open_to_read(self):
        self.assertEqual(self.page.ask("GET", "/")[0], 200)
        status, body = self.page.ask("GET", "/api/mode")
        self.assertEqual((status, json.loads(body)), (200, {"locked": True}))

    def test_the_network_list_needs_the_setup_password(self):
        self.assertEqual(self.page.ask("GET", "/api/networks")[0], 401)
        self.assertEqual(
            self.page.ask("GET", "/api/networks", headers={"X-Setup-Password": "wrong"})[0], 401
        )
        self.scan.assert_not_called()
        status, body = self.page.ask(
            "GET", "/api/networks", headers={"X-Setup-Password": PASSWORD}
        )
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(body)["networks"], [NETWORK])
        self.scan.assert_called_once()

    def test_choosing_a_network_needs_the_setup_password_too(self):
        self.assertEqual(self.page.ask(*connect_request())[0], 401)
        self.assertIsNone(self.page.server.selection)

        status, _ = self.page.ask(*connect_request(**{"X-Setup-Password": PASSWORD}))
        self.assertEqual(status, 202)
        self.assertIn("ssid=6e6574", self.page.server.selection)

    def test_a_request_from_another_page_is_refused(self):
        method, path, body, headers = connect_request(**{"X-Setup-Password": PASSWORD})
        headers["Origin"] = "http://evil.example"
        self.assertEqual(self.page.ask(method, path, body, headers)[0], 403)
        self.assertIsNone(self.page.server.selection)

    def test_an_unknown_host_name_is_refused_not_redirected(self):
        self.assertEqual(self.page.ask("GET", "/", host="example.com")[0], 421)


class HotspotMode(unittest.TestCase):
    """On the setup hotspot the Wi-Fi password was the proof."""

    def setUp(self):
        patcher = mock.patch.object(setup, "ADDRESS", "127.0.0.1")
        patcher.start()
        self.addCleanup(patcher.stop)
        self.page = Page()
        self.addCleanup(self.page.close)

    def test_it_lists_and_connects_without_the_setup_password(self):
        self.assertEqual(self.page.ask("GET", "/api/mode")[1], b'{"locked": false}')
        status, body = self.page.ask("GET", "/api/networks")
        self.assertEqual((status, json.loads(body)["networks"]), (200, [NETWORK]))
        self.assertEqual(self.page.ask(*connect_request())[0], 202)

    def test_other_hosts_are_sent_to_the_setup_address(self):
        status, _ = self.page.ask("GET", "/generate_204", host="connectivitycheck.gstatic.com")
        self.assertEqual(status, 302)


class Done(Exception):
    """Ends the loop of `supervise`, which never returns by itself."""


class Supervising(unittest.TestCase):
    """Which network the board is on after each outcome."""

    def setUp(self):
        import tempfile

        directory = Path(tempfile.mkdtemp())
        self.addCleanup(lambda: __import__("shutil").rmtree(directory))
        self.saved = directory / "wpa_supplicant.conf"
        for name, value in (("RUN", directory), ("SAVED", self.saved)):
            patcher = mock.patch.object(setup, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        sleep = mock.patch.object(setup.time, "sleep")
        sleep.start()
        self.addCleanup(sleep.stop)
        self.scan = mock.patch.object(setup, "scan_networks", return_value={}).start()
        self.addCleanup(mock.patch.stopall)
        self.tried = []

    def run_with(self, outcomes, hotspot=("candidate",)):
        """Runs the loop. Each connection attempt gets the next of `outcomes`:
        a pair of whether it joined and the network chosen meanwhile."""
        outcomes = iter(outcomes)
        hotspots = iter(hotspot)

        def connect(config, ssid, password, persist=False, message=""):
            self.tried.append((config.name, persist, message))
            try:
                return next(outcomes)
            except StopIteration:
                raise Done from None

        def serve_setup(networks, message, ssid, password):
            self.tried.append(("hotspot", None, message))
            try:
                return next(hotspots)
            except StopIteration:
                raise Done from None

        with (
            mock.patch.object(setup, "connect", connect),
            mock.patch.object(setup, "serve_setup", serve_setup),
        ):
            with self.assertRaises(Done):
                setup.supervise("Noctum Setup 000000", PASSWORD)

    def test_a_new_board_offers_the_hotspot_and_asks_again_if_the_network_fails(self):
        self.run_with([(False, None)])
        self.assertEqual(
            [(name, persist) for name, persist, _ in self.tried],
            [("hotspot", None), ("candidate.conf", True), ("hotspot", None)],
        )
        self.assertIn("couldn't join", self.tried[2][2])

    def test_a_saved_network_is_tried_first(self):
        self.saved.write_text("saved")
        self.run_with([])
        self.assertEqual(self.tried, [("wpa_supplicant.conf", False, "")])

    def test_another_network_chosen_while_joined_is_tried_and_kept(self):
        self.saved.write_text("saved")
        self.run_with([(True, "network={}"), (True, None)])
        self.assertEqual(
            self.tried[:2],
            [("wpa_supplicant.conf", False, ""), ("candidate.conf", True, "")],
        )

    def test_when_the_new_network_fails_the_old_one_is_rejoined_with_a_message(self):
        self.saved.write_text("saved")
        self.run_with([(True, "network={}"), (False, None), (True, None)])
        name, persist, message = self.tried[2]
        self.assertEqual((name, persist), ("wpa_supplicant.conf", False))
        self.assertIn("couldn't join", message)

    def test_a_lost_connection_retries_the_saved_network_then_offers_the_hotspot(self):
        self.saved.write_text("saved")
        self.run_with([(True, None), (False, None)], hotspot=("candidate", "candidate"))
        self.assertEqual(
            self.tried[:3],
            [
                ("wpa_supplicant.conf", False, ""),
                ("wpa_supplicant.conf", False, ""),
                ("hotspot", None, ""),
            ],
        )


if __name__ == "__main__":
    unittest.main()
