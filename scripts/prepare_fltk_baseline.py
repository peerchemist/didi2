#!/usr/bin/env python3
"""Build the archived FLTK implementation separately, for repeatable comparisons."""
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile

root = Path(__file__).resolve().parents[1]
source = root / 'target/comparison/fltk/source'
build = root / 'target/comparison/fltk-build'
source.mkdir(parents=True, exist_ok=True)
with tarfile.open(root / 'docs/fltk-baseline-source.tar.gz') as archive:
    archive.extractall(source, filter='data')
subprocess.run(['cargo', 'build', '--manifest-path', str(source / 'Cargo.toml'),
                '--release', '--locked', '--bins', '--examples', '--target-dir', str(build)], check=True)
extension = '.exe' if sys.platform == 'win32' else ''
for name, relative in [('didi', 'didi'), ('memory_floor', 'examples/memory_floor')]:
    destination = root / f'target/comparison/fltk/{name}{extension}'
    shutil.copy2(build / f'release/{relative}{extension}', destination)
    print(destination)
