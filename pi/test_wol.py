import tempfile
import unittest
from pathlib import Path
from unittest import mock

import wol

MAC = "70:85:c2:fc:ed:7a"


class Pruebas(unittest.TestCase):
    def setUp(self):
        carpeta = tempfile.TemporaryDirectory()
        self.addCleanup(carpeta.cleanup)
        self.archivo = Path(carpeta.name) / "seq"
        parche = mock.patch.object(wol, "despertar")
        self.despertar = parche.start()
        self.addCleanup(parche.stop)

    def paso(self, seq, edad=0):
        self.despertar.reset_mock()
        wol.paso(mock.Mock(seq=lambda: (seq, edad)), self.archivo, MAC)
        return self.despertar.called

    def test_solo_enciende_cuando_cambia(self):
        self.assertFalse(self.paso("a"))
        self.assertFalse(self.paso("a"))
        self.assertTrue(self.paso("b"))
        self.assertFalse(self.paso("b"))
        self.assertTrue(self.paso("c"))

    def test_orden_vieja_se_guarda_sin_encender(self):
        self.paso("a")
        self.assertFalse(self.paso("b", wol.CADUCA + 1))
        self.assertFalse(self.paso("b"))

    def test_si_no_puede_enviar_lo_reintenta(self):
        self.paso("a")
        self.despertar.side_effect = OSError
        with self.assertRaises(OSError):
            self.paso("b")
        self.despertar.side_effect = None
        self.assertTrue(self.paso("b"))

    def test_paquete(self):
        p = wol.paquete(MAC)
        self.assertEqual(len(p), 102)
        self.assertEqual(p[:12], b"\xff" * 6 + bytes.fromhex("7085c2fced7a"))
        with self.assertRaises(ValueError):
            wol.paquete("70:85")


if __name__ == "__main__":
    unittest.main()
