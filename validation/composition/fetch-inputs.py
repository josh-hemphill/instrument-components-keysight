#!/usr/bin/env python3
"""Fetch pinned source goldens and the same qualified device archives on every OS."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import subprocess
import urllib.request
from instrument_driver_tools.feeds import extract

ROOT = Path(__file__).resolve().parent


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--sources-only', action='store_true')
    parser.add_argument('--sdk-artifacts', type=Path)
    parser.add_argument('--cohort-validators', type=Path)
    parser.add_argument('--artifact-cache', type=Path)
    args = parser.parse_args()
    out = args.output.resolve()
    if out.exists():
        raise ValueError('New input directory required')
    out.mkdir(parents=True)
    lock = json.loads((ROOT / 'composition-lock.json').read_text())
    cohort = json.loads((ROOT / 'device-cohort.json').read_text())
    if hashlib.sha256((ROOT / 'device-cohort.json').read_bytes().replace(b'\r\n', b'\n')).hexdigest() != lock['deviceCohortSha256'] or cohort['sdkCohort']['sourceCommit'] != lock['sdkCommit']:
        raise ValueError('Device cohort differs from composition lock')
    if [(r['vendor'], r['sourceCommit']) for r in lock['drivers']] != [(r['vendor'], r['sourceCommit']) for r in cohort['drivers']]:
        raise ValueError('Composition sources differ from selected device archives')
    if not args.sources_only:
        if args.sdk_artifacts is None or args.cohort_validators is None:
            parser.error('Artifact intake requires selected SDK and validators')
        command = ['python', str(args.cohort_validators / 'tools/intake-device-cohort.py'), '--lock', str(ROOT / 'device-cohort.json'), '--sdk-artifact', str(args.sdk_artifacts), '--output', str(out / 'drivers')]
        if args.artifact_cache:
            command += ['--artifact-cache', str(args.artifact_cache)]
        subprocess.run(command, check=True)
    records = []
    for row in lock['drivers']:
        vendor = row['vendor']
        qualified = next(r for r in cohort['drivers'] if r['vendor'] == vendor)
        if (row['repository'], row['sourceCommit']) != (qualified['repository'], qualified['sourceCommit']):
            raise ValueError('Unexpected source identity')
        archive = out / (vendor + '-source.tar.gz')
        request = urllib.request.Request('https://codeload.github.com/' + row['repository'] + '/tar.gz/' + row['sourceCommit'])
        with urllib.request.urlopen(request, timeout=120) as source, archive.open('xb') as destination:
            total = 0
            while chunk := source.read(65536):
                total += len(chunk)
                if total > 64 * 1024**2:
                    raise ValueError('Source archive exceeds bound')
                destination.write(chunk)
        raw = out / (vendor + '-source')
        extract(archive, raw)
        roots = list(raw.iterdir())
        if len(roots) != 1 or not roots[0].is_dir():
            raise ValueError('Unexpected source root')
        source = out / 'sources' / vendor
        source.parent.mkdir(exist_ok=True)
        roots[0].rename(source)
        for file, expected in row['goldenFiles'].items():
            parts = PurePosixPath(file).parts
            if not parts or '..' in parts or file.startswith('/') or '\\' in file or ':' in file:
                raise ValueError('Unexpected source path')
            if hashlib.sha256((source / file).read_bytes().replace(b'\r\n', b'\n')).hexdigest() != expected:
                raise ValueError('Golden source hash mismatch: ' + vendor + '/' + file)
        source_descriptor = (source / 'validation/sdk-cohort.json').read_bytes()
        if json.loads(source_descriptor) != cohort['sdkCohort'] or hashlib.sha256(source_descriptor.replace(b'\r\n', b'\n')).hexdigest() != cohort['sdkCohortSha256']:
            raise ValueError('Source SDK descriptor differs')
        if args.sdk_artifacts and source_descriptor.replace(b'\r\n', b'\n') != (args.sdk_artifacts / 'sdk-cohort.json').read_bytes().replace(b'\r\n', b'\n'):
            raise ValueError('Selected SDK descriptor differs from source')
        records.append(dict(vendor=vendor, sourceCommit=row['sourceCommit'], sourceArchiveSha256=sha(archive), canonicalArtifactId=qualified['canonical']['artifactId']))
        print('Verified locked source ' + vendor, flush=True)
    report = dict(lockSha256=sha(ROOT / 'composition-lock.json'), deviceCohortSha256=sha(ROOT / 'device-cohort.json'), drivers=records)
    (out / 'verified-inputs.json').write_text(json.dumps(report, indent=2) + '\n')
    if not args.sources_only:
        (out / 'drivers/verified-inputs.json').write_text(json.dumps(report, indent=2) + '\n')


if __name__ == '__main__':
    main()
