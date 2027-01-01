#!/usr/bin/env python3
"""Check the frame witnesses used by the interactive benchmark driver."""

from pathlib import Path
import runpy
from tempfile import TemporaryDirectory
import unittest


BENCH = runpy.run_path(str(Path(__file__).with_name('bench-interactive.py')))
Finder = BENCH['Finder']
FRAME_END = BENCH['FRAME_END']
ROW = BENCH['ROW']
count_marker = BENCH['count_marker']


class Screen:
    def __init__(self, *reads):
        self.reads = iter(reads)
        self.count = 0

    def read(self, _timeout):
        self.count += 1
        return next(self.reads)


class LoadWitnesses(unittest.TestCase):
    def test_list_and_final_count_can_arrive_in_either_order(self):
        for count_first in (True, False):
            with self.subTest(count_first=count_first):
                finder = Finder.__new__(Finder)
                finder.pending = finder.log = b''
                finder.timeout = 1
                finder.with_children = False
                count, row = b'  1/1', b'> r00000000'
                first, second = (count, row) if count_first else (row, count)
                finder.screen = Screen(first + FRAME_END + second, FRAME_END)
                listed, counted = finder.until_all(ROW, count_marker(1, 1))
                self.assertEqual(finder.screen.count, 2)
                if count_first:
                    self.assertLessEqual(counted, listed)
                else:
                    self.assertLessEqual(listed, counted)


class WalkerFixtures(unittest.TestCase):
    def test_names_count_and_shape(self):
        with TemporaryDirectory() as directory:
            for shape, depth, leaf_dirs in [
                ('sharded', 1, 2), ('wide', 1, 101), ('deep', 33, 2), ('flat', 0, 1),
            ]:
                with self.subTest(shape=shape):
                    root = BENCH['fixture'](Path(directory), 'walker', 1001, shape)
                    files = [p for p in root.rglob('*') if p.is_file()]
                    self.assertEqual(sorted(p.name for p in files), [f'r{i:08d}' for i in range(1001)])
                    self.assertEqual({len(p.relative_to(root).parts) - 1 for p in files}, {depth})
                    self.assertEqual(len({p.parent for p in files}), leaf_dirs)


if __name__ == '__main__':
    unittest.main()
