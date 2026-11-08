#!/usr/bin/env python3
"""Isolate the Rust process, linked audio frameworks, and actual playback without any GUI."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import sys


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('file', help='A local audio file longer than the measurement interval')
    parser.add_argument('--repeats', type=int, default=3)
    parser.add_argument('--seconds', type=float, default=8)
    parser.add_argument('--output', default='docs/audio-comparison.json')
    args=parser.parse_args()
    if args.repeats<1 or args.seconds<=3:
        parser.error('repeats must be positive; seconds must exceed 3')
    root=Path(__file__).resolve().parents[1]
    file=Path(args.file).resolve()
    if not file.is_file():
        parser.error('Audio file does not exist')
    extension='.exe' if sys.platform=='win32' else ''
    examples=root/'target/release/examples'
    scenarios=[('rust_process',examples/f'process_floor{extension}',file.parent),
               ('audio_linked_idle',examples/f'audio_only{extension}',file.parent),
               ('audio_playback',examples/f'audio_only{extension}',file)]
    result={'date_utc':datetime.now(timezone.utc).isoformat(),
            'audio_source_sha256':hashlib.sha256((root/'src/audio.rs').read_bytes()).hexdigest(),
            'file_sha256':hashlib.sha256(file.read_bytes()).hexdigest(),
            'runs':[], 'summary':{}}
    destination=root/args.output
    for repeat in range(args.repeats):
        for name,binary,location in (scenarios if repeat%2==0 else reversed(scenarios)):
            completed=subprocess.run([sys.executable,str(root/'scripts/measure_memory.py'),str(location),
                '--binary',str(binary),'--seconds',str(args.seconds)],cwd=root,text=True,capture_output=True)
            if completed.returncode not in (0,1):
                raise RuntimeError(completed.stderr)
            try: report=json.loads(completed.stdout)
            except ValueError as error: raise RuntimeError(completed.stderr or completed.stdout) from error
            report.update(scenario=name,repeat=repeat+1)
            result['runs'].append(report)
            destination.write_text(json.dumps(result,indent=2)+'\n')
            print(f'{name:18s} run {repeat+1}: peak {report["sampled_peak_mb"]} MB, steady {report["steady_mean_mb"]} MB',flush=True)
    for name,_,_ in scenarios:
        runs=[r for r in result['runs'] if r['scenario']==name]
        result['summary'][name]={
            'median_peak_mb':round(statistics.median(r['sampled_peak_mb'] for r in runs),2),
            'median_steady_mb':round(statistics.median(r['steady_mean_mb'] for r in runs),2),
            'max_peak_mb':max(r['sampled_peak_mb'] for r in runs),
            'all_under_30_mb':all(r['passes'] for r in runs),
        }
    destination.write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result['summary'],indent=2))


if __name__=='__main__':
    main()
