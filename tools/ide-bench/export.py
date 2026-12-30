#!/usr/bin/env python3 -I
"""Medians per project, mode and IDE, into the site's content/benchmarks.json:
the IDEs with results here replace their own, and the others stay.

    export.py site/content/benchmarks.json
"""
import glob, json, os, re, statistics, sys

R = os.path.join(os.environ.get('IDE_BENCH_DIR', '/private/tmp/bench'), 'results')
PROJECTS = ['ossido', 'video-vault', 'vapor', 'django', 'vscode']
IDES = ['oxide', 'rustrover', 'xcode', 'pycharm', 'webstorm', 'openidea']


def med(xs):
    xs = [x for x in xs if x is not None]
    return statistics.median(xs) if xs else None


def summary(d):
    s = d['samples']
    out = dict(window=d.get('t_window'), ready=d.get('t_ready'), peak=d['peak_footprint'], written=d['disk_written'],
               peak_parts=d.get('peak_by_cat', {}))
    if d.get('t_ready') is not None:
        out.update(cpu=d['cpu_to_ready'], energy=d['energy_to_ready'], ready_mem=d['footprint_ready'],
                   idle_mem=d['footprint_idle_end'], idle_cpu=d['idle_cpu'], wakeups=d['idle_wakeups'],
                   procs=d['procs_ready'], threads=d['threads_ready'], parts=d.get('by_cat_idle_end', {}))
    else:
        # Never settled: when its builds ended, and the last minute instead of a minute at rest.
        built = [x['t'] for x in s if x['by_cat'].get('builds') or x['by_cat'].get('cargo / rustc')]
        last = [x for x in s if x['t'] >= s[-1]['t'] - 60]
        dt = last[-1]['t'] - last[0]['t']
        out.update(settled=False, built=max(built) if built else None, cpu=s[-1]['cpu_s'], energy=s[-1]['energy'],
                   idle_mem=s[-1]['foot'], idle_cpu=(last[-1]['cpu_s'] - last[0]['cpu_s']) / dt,
                   wakeups=(last[-1]['wake'] - last[0]['wake']) / dt, procs=s[-1]['procs'], threads=s[-1]['threads'],
                   parts=s[-1]['by_cat'], limit=s[-1]['t'])
    return out


runs = {}
for p in glob.glob(f'{R}/*.json'):
    m = re.match(r'(\w+)-(' + '|'.join(PROJECTS) + r')-(\w+)-(fresh|reopen)\.json$', os.path.basename(p))
    if not m or m.group(3) == 'warmup':
        continue
    d = json.load(open(p))
    if not (d.get('display_ok') and d.get('front_ok')):
        print('not counted:', p, file=sys.stderr)
        continue
    ide, project, _, mode = m.groups()
    runs.setdefault(project, {}).setdefault(mode, {}).setdefault(ide, []).append(summary(d))

path = sys.argv[1]
out = json.load(open(path))
for project, modes in runs.items():
    for mode, ides in modes.items():
        for ide, rs in ides.items():
            keys = {k for r in rs for k in r if k not in ('parts', 'peak_parts')}
            row = {'runs': len(rs)}
            for k in keys:
                vals = [r.get(k) for r in rs]
                row[k] = vals[0] if isinstance(vals[0], bool) else med(vals)
            for k in ('parts', 'peak_parts'):
                cats = {c for r in rs for c in r[k]}
                row[k] = {c: int(med([r[k].get(c, 0) for r in rs])) for c in cats if med([r[k].get(c, 0) for r in rs])}
            out.setdefault(project, {}).setdefault(mode, {})[ide] = row
with open(path, 'w') as f:
    json.dump(out, f, indent=1, sort_keys=True)
    f.write('\n')
