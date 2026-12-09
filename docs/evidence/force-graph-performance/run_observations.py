#!/usr/bin/env python3
"""Observe an intentional graph redesign; this is not a geometry-equivalent optimization gate."""

import argparse
import hashlib
import importlib.util
import json
import platform
import statistics
import subprocess
import time
from pathlib import Path


def sha(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')


def fixture_digest(directory):
    source = (directory / 'crates/stgraph-ui/examples/perf_dashboard.rs').read_text()
    start = source.index('fn fixture(')
    end = source.index('\nfn paint(', start)
    return hashlib.sha256(source[start:end].encode()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--repo', type=Path, required=True)
    parser.add_argument('--baseline-dir', type=Path, required=True)
    parser.add_argument('--candidate-dir', type=Path, required=True)
    parser.add_argument('--binary-dir', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    spec = importlib.util.spec_from_file_location('dashboard_measure', args.repo / 'scripts/measure-ui-dashboard.py')
    helper = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(helper)
    manifests = {name: helper.source_manifest(directory) for name, directory in [('baseline', args.baseline_dir), ('candidate', args.candidate_dir)]}
    fixtures = {name: fixture_digest(directory) for name, directory in [('baseline', args.baseline_dir), ('candidate', args.candidate_dir)]}
    if fixtures['baseline'] != fixtures['candidate']:
        raise ValueError('The fixture constructor changed across implementations')
    binaries = {
        name: {mode: args.binary_dir / f'{name}-{mode}' for mode in ('timing', 'allocations')}
        for name in ('baseline', 'candidate')
    }
    report = {
        'formatVersion': 1,
        'passed': False,
        'complete': False,
        'scope': 'Native CPU observations of an intentional graph-rendering redesign at 1440x900. Two AB/BA pairs; normal timing and allocation executables are distinct. Not a speedup, cross-engine geometry equivalence, GPU/browser FPS or peak-memory claim.',
        'method': 'Unmodified parent perf_dashboard harness versus candidate harness with bounded premeasurement settling. Fixtures and semantic counts must match across implementations; repeated full geometry must match within each implementation and across its timing/allocation builds. Initial graph construction/settling are excluded from frame samples. Raw process elapsed seconds include setup and output hashing and are recorded separately.',
        'platform': {'system': platform.system(), 'release': platform.release(), 'machine': platform.machine(), 'python': platform.python_version()},
        'settings': {'repeats': 2, 'warmup': 32, 'samples': 40, 'allocationSamples': 8, 'timeoutSeconds': 180},
        'sourceInputs': manifests,
        'fixtureConstructorSha256': fixtures,
        'sourceManifestSha256': {name: hashlib.sha256(json.dumps(manifest, sort_keys=True).encode()).hexdigest() for name, manifest in manifests.items()},
        'artifacts': {name: {mode: helper.artifact(binary) for mode, binary in modes.items()} for name, modes in binaries.items()},
        'runner': {'path': str(Path(__file__).resolve()), 'sha256': sha(Path(__file__).resolve())},
        'validator': {'path': 'scripts/measure-ui-dashboard.py', 'sha256': sha(args.repo / 'scripts/measure-ui-dashboard.py'), 'modified': False},
        'runs': [],
    }
    report_path = args.output / 'observations.json'
    save(report_path, report)
    configurations = [(case, size) for size in (1000, 10000) for case in ('graph_steady', 'graph_filters')]
    try:
        for repeat in range(2):
            order = ('baseline', 'candidate') if repeat == 0 else ('candidate', 'baseline')
            for case, size in configurations if repeat == 0 else reversed(configurations):
                for mode in ('timing', 'allocations'):
                    for runtime in order:
                        count = 40 if mode == 'timing' else 8
                        binary = binaries[runtime][mode]
                        command = [str(binary), '--case', case, '--size', str(size), '--samples', str(count), '--warmup', '32']
                        stem = f'{repeat + 1}-{case}-{size}-{mode}-{runtime}'
                        run = {'repeat': repeat + 1, 'runtime': runtime, 'case': case, 'size': size, 'mode': mode, 'command': command, 'stdoutFile': stem + '.stdout.json', 'stderrFile': stem + '.stderr.txt'}
                        report['runs'].append(run)
                        print(f'{repeat+1}/2 {case} {size} {mode} {runtime}', flush=True)
                        started = time.monotonic()
                        try:
                            result = subprocess.run(command, cwd=args.output, text=True, capture_output=True, timeout=180)
                        except subprocess.TimeoutExpired as error:
                            run.update(exitCode=None, processElapsedSeconds=time.monotonic() - started, error='timeout')
                            for field, value in [('stdoutFile', error.stdout), ('stderrFile', error.stderr)]:
                                (args.output / run[field]).write_text(value.decode(errors='replace') if isinstance(value, bytes) else value or '')
                            raise
                        run.update(exitCode=result.returncode, processElapsedSeconds=time.monotonic() - started)
                        (args.output / run['stdoutFile']).write_text(result.stdout)
                        (args.output / run['stderrFile']).write_text(result.stderr)
                        if result.returncode:
                            raise RuntimeError(f'{stem}: exit {result.returncode}: {result.stderr[-2000:]}')
                        run['observation'] = helper.validate_observation(json.loads(result.stdout), case, size, mode, count, 32)
                        helper.equivalence([previous['observation'] for previous in report['runs'] if previous['runtime'] == runtime and previous['case'] == case and previous['size'] == size and 'observation' in previous])
                        if runtime == 'candidate' and not 1 <= run['observation'].get('settleFrames', 0) <= 600:
                            raise ValueError(f'{stem}: missing or exceeded settling budget')
                        save(report_path, report)
        report['results'] = []
        for case, size in configurations:
            matching = [run for run in report['runs'] if run['case'] == case and run['size'] == size]
            runtimes = {}
            representatives = {}
            for runtime in ('baseline', 'candidate'):
                observations = [run['observation'] for run in matching if run['runtime'] == runtime]
                helper.equivalence(observations)
                runtimes[runtime] = helper.mode_summaries(observations)
                representatives[runtime] = observations[0]
            semantic_keys = ('case', 'size', 'screen', 'fixture', 'semanticChecks')
            for key in semantic_keys:
                if representatives['baseline'][key] != representatives['candidate'][key]:
                    raise ValueError(f'{case} {size}: mismatched semantic field {key}')
            visual_equal = all(
                representatives['baseline']['phaseOutputs'][phase]['visibleOutputSha256'] == output['visibleOutputSha256']
                for phase, output in representatives['candidate']['phaseOutputs'].items()
            )
            result = {
                'case': case, 'size': size,
                'withinImplementationGeometryAndInstrumentationEqual': True,
                'crossImplementationFixtureConstructorAndSemanticCountsEqual': True,
                'crossImplementationFullModelDigestsEqual': representatives['baseline']['inputSha256'] == representatives['candidate']['inputSha256'],
                'modelDigestDifferenceReason': 'Candidate adds Resource.scope_revision metadata to the serialized model. Input/final equality is required within each implementation; the graph fixture constructor is byte-identical across implementations.',
                'crossImplementationVisibleGeometryEqual': visual_equal,
                'crossImplementationVisibleGeometryEqualityRequired': False,
                'visualDifferenceReason': 'Intentional redesign: free force-layout circles/straight links, zoom-dependent labels and changed viewport density replace layered rectangular cards/bezier links.',
                'inputSha256': {runtime: observation['inputSha256'] for runtime, observation in representatives.items()},
                'semanticChecks': representatives['baseline']['semanticChecks'],
                'runtimes': runtimes,
                'geometry': {runtime: observation['phaseOutputs'] for runtime, observation in representatives.items()},
                'settleFrames': {runtime: [run['observation'].get('settleFrames') for run in matching if run['runtime'] == runtime] for runtime in ('baseline', 'candidate')},
                'timingPairs': [],
            }
            for repeat in (1, 2):
                pair = [run for run in matching if run['repeat'] == repeat and run['mode'] == 'timing']
                result['timingPairs'].append({'repeat': repeat, 'order': [run['runtime'] for run in pair], 'medianFrameNs': {run['runtime']: statistics.median(sample['frameNs'] for sample in run['observation']['samples']) for run in pair}})
            report['results'].append(result)
        report['complete'] = True
        report['passed'] = True
    except Exception as error:
        report['error'] = {'type': type(error).__name__, 'message': str(error)}
        raise
    finally:
        save(report_path, report)
    print(json.dumps({'passed': report['passed'], 'runs': len(report['runs']), 'report': str(report_path)}))


if __name__ == '__main__':
    main()
