import tempfile
import unittest
from pathlib import Path
from unittest import mock

import wol

MAC = "70:85:c2:fc:ed:7a"


class WolTests(unittest.TestCase):
    def setUp(self):
        tmpdir = tempfile.TemporaryDirectory()
        self.addCleanup(tmpdir.cleanup)
        self.state_file = Path(tmpdir.name) / "seq"
        patcher = mock.patch.object(wol, "send_wake")
        self.send_wake = patcher.start()
        self.addCleanup(patcher.stop)

    def step(self, seq, age=0):
        self.send_wake.reset_mock()
        wol.step(mock.Mock(seq=lambda: (seq, age)), self.state_file, MAC)
        return self.send_wake.called

    def test_wakes_only_on_change(self):
        self.assertFalse(self.step("a"))
        self.assertFalse(self.step("a"))
        self.assertTrue(self.step("b"))
        self.assertFalse(self.step("b"))
        self.assertTrue(self.step("c"))

    def test_stale_order_is_saved_without_waking(self):
        self.step("a")
        self.assertFalse(self.step("b", wol.MAX_AGE + 1))
        self.assertFalse(self.step("b"))

    def test_retries_when_send_fails(self):
        self.step("a")
        self.send_wake.side_effect = OSError
        with self.assertRaises(OSError):
            self.step("b")
        self.send_wake.side_effect = None
        self.assertTrue(self.step("b"))

    def test_magic_packet(self):
        pkt = wol.magic_packet(MAC)
        self.assertEqual(len(pkt), 102)
        self.assertEqual(pkt[:12], b"\xff" * 6 + bytes.fromhex("7085c2fced7a"))
        with self.assertRaises(ValueError):
            wol.magic_packet("70:85")


if __name__ == "__main__":
    unittest.main()
