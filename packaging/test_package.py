"""Packaging regressions that run on every CI host without native build tools."""

from pathlib import Path
import struct
import unittest

ROOT = Path(__file__).resolve().parent.parent


class WindowsIconTests(unittest.TestCase):
    def test_windows_icon_is_a_valid_multisize_ico(self):
        data = (ROOT / "packaging/kkode.ico").read_bytes()
        reserved, kind, count = struct.unpack_from("<HHH", data)
        self.assertEqual((reserved, kind), (0, 1))
        self.assertGreater(count, 1)
        sizes = set()
        for index in range(count):
            width, height, _, _, planes, bits, length, offset = struct.unpack_from("<BBBBHHII", data, 6 + index * 16)
            width, height = width or 256, height or 256
            self.assertEqual((planes, bits), (1, 32))
            self.assertGreaterEqual(offset, 6 + 16 * count)
            self.assertLessEqual(offset + length, len(data))
            image = data[offset:offset + length]
            self.assertEqual(image[:8], b"\x89PNG\r\n\x1a\n")
            self.assertEqual(struct.unpack_from(">II", image, 16), (width, height))
            sizes.add(width)
        self.assertTrue({16, 32, 48, 256}.issubset(sizes))


if __name__ == "__main__":
    unittest.main()
