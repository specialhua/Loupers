"""Read-only wgpu scan and scroll benchmark. Build the release binary first."""
import json
from pathlib import Path
import subprocess
import sys

folder = Path(sys.argv[1]).resolve(strict=True)
out = Path('target/similarity').resolve()
assert not out.is_relative_to(folder)
out.mkdir(exist_ok=True)
reference = None
for workers in (2, 3, 4):
    report = out / f'{workers}.json'
    subprocess.run(['target/release/loupers', '--read-only', '--bench-similarity',
                    '--folder', folder, '--workers', str(workers), '--bench-out', report],
                   check=True, timeout=600)
    data = json.loads(report.read_text())
    print(workers, data['photos'], 'cancel_ms', data['cancel_ms'], data['incremental_cancel_ms'], flush=True)
    assert data['incremental_cancel_ms'] is not None
    assert data['photos'] == 10_000 and data['cancel_ms'] is not None
    for phase in ('full', 'incremental', 'changed'):
        row = data[phase]
        groups = [row.pop(str(p)) for p in (50, 65, 75, 90)]
        print(phase, row, [len(g) for g in groups], flush=True)
        if reference is None:
            reference = groups
        assert reference == groups and row['errors'] == 0 and row['frames'] > 0
        if phase == 'incremental':
            assert row['extractions'] == 0
        if phase == 'changed':
            assert 100 <= row['extractions'] < 10_000
