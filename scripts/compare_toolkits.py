#!/usr/bin/env python3
"""Sequential, matched Slint/FLTK release measurements. No screenshots during sampling."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import sys
import tarfile
import wave


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repeats', type=int, default=3)
    parser.add_argument('--seconds', type=float, default=8)
    parser.add_argument('--output', default='docs/toolkit-comparison.json')
    args = parser.parse_args()
    if args.repeats < 1 or args.seconds <= 3:
        parser.error('repeats must be positive; seconds must exceed the 3-second warmup')
    root = Path(__file__).resolve().parents[1]
    fixture = root / 'target/comparison/fixture/Music'
    fixture.mkdir(parents=True, exist_ok=True)
    for name in ['Ambient', 'Electronic', 'Jazz', 'Live recordings']:
        (fixture / name).mkdir(exist_ok=True)
    files = []
    for index, name in enumerate(['Opening', 'Night drive', 'Quiet places', 'Home again'], 1):
        path = fixture / f'{index:02} - {name}.wav'
        with wave.open(str(path), 'wb') as output:
            output.setnchannels(2)
            output.setsampwidth(2)
            output.setframerate(44100)
            for _ in range(30):
                output.writeframes(bytes(44100 * 4))
        files.append(path)
    extension = '.exe' if sys.platform == 'win32' else ''
    binaries = {
        'slint': root / f'target/comparison/slint/didi{extension}',
        'slint_blank': root / f'target/comparison/slint/memory_floor{extension}',
        'fltk': root / f'target/comparison/fltk/didi{extension}',
        'fltk_blank': root / f'target/comparison/fltk/memory_floor{extension}',
    }
    for binary in binaries.values():
        if not binary.is_file():
            parser.error(f'Missing binary: {binary}; preserve/build both baselines first.')
    archive = root / 'docs/slint-baseline-source.tar.gz'
    with tarfile.open(archive) as source:
        old_audio = source.extractfile('src/audio.rs').read()
    unchanged_audio = old_audio == (root / 'src/audio.rs').read_bytes()
    if not unchanged_audio:
        parser.error('Audio implementation changed; this comparison expects identical audio code.')
    result = {
        'date_utc': datetime.now(timezone.utc).isoformat(),
        'versions': {'slint': '1.18.1 (Winit/software)', 'fltk': '1.4.5 (fltk-rs 1.5.23)'},
        'logical_window': [900, 500], 'audio_implementation_identical': unchanged_audio,
        'audio_source_sha256': hashlib.sha256(old_audio).hexdigest(),
        'fixture': '4 silent 30-second stereo 44.1 kHz 16-bit PCM WAV files; 4 empty subdirectories',
        'repeats': args.repeats, 'runs': [], 'summary': {},
    }
    destination = root / args.output
    destination.parent.mkdir(parents=True, exist_ok=True)
    for repeat in range(args.repeats):
        # Alternate toolkit order to reduce ordering effects; never run two players together.
        toolkits = ['slint', 'fltk'] if repeat % 2 == 0 else ['fltk', 'slint']
        for scenario in ['blank', 'idle', 'playback']:
            for toolkit in toolkits:
                binary = binaries[toolkit + ('_blank' if scenario == 'blank' else '')]
                location = files[0] if scenario == 'playback' else fixture
                command = [sys.executable, str(root / 'scripts/measure_memory.py'), str(location), '--binary', str(binary), '--seconds', str(args.seconds)]
                completed = subprocess.run(command, cwd=root, text=True, capture_output=True)
                if completed.returncode not in (0, 1):
                    raise RuntimeError(completed.stderr)
                try:
                    report = json.loads(completed.stdout)
                except ValueError as error:
                    raise RuntimeError(completed.stderr or completed.stdout) from error
                report.update(toolkit=toolkit, scenario=scenario, repeat=repeat + 1)
                result['runs'].append(report)
                destination.write_text(json.dumps(result, indent=2) + '\n')
                print(f'{toolkit:5s} {scenario:8s} run {repeat + 1}: peak {report["sampled_peak_mb"]:.2f} MB, steady {report["steady_mean_mb"]:.2f} MB, CPU {report["steady_cpu_percent_one_core"]}%', flush=True)
    for toolkit in ['slint', 'fltk']:
        for scenario in ['blank', 'idle', 'playback']:
            runs = [r for r in result['runs'] if r['toolkit'] == toolkit and r['scenario'] == scenario]
            result['summary'][f'{toolkit}_{scenario}'] = {
                'median_peak_mb': round(statistics.median(r['sampled_peak_mb'] for r in runs), 2),
                'median_steady_mb': round(statistics.median(r['steady_mean_mb'] for r in runs), 2),
                'max_peak_mb': max(r['sampled_peak_mb'] for r in runs),
                'binary_bytes': runs[0]['binary_bytes'],
                'all_under_30_mb': all(r['passes'] for r in runs),
            }
    destination.write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result['summary'], indent=2))


if __name__ == '__main__':
    main()
