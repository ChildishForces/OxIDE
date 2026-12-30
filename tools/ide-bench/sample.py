#!/usr/bin/env python3 -I
"""Launch an IDE on a project and measure it.

Every process the IDE accounts for is counted: its descendants, and any
process whose *responsible* process (macOS's attribution, as Activity Monitor
uses) is the IDE, which catches WebKit's XPC helpers (WebContent, GPU,
Networking) that launchd parents, not the app.

    sample.py LABEL APP_PATH OUT.json [--env K=V ...] -- ARGS...
"""
import ctypes
import json
import os
import subprocess
import sys
import time

lib = ctypes.CDLL('/usr/lib/libSystem.B.dylib')
responsible = lib.responsibility_get_pid_responsible_for_pid
responsible.restype = ctypes.c_int
responsible.argtypes = [ctypes.c_int]

U64 = ctypes.c_uint64
# Where run.sh built the helpers.
BENCH = os.environ.get('IDE_BENCH_DIR', '/private/tmp/bench')


class RUsageV6(ctypes.Structure):
    _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [(n, U64) for n in (
        'user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size resident_size phys_footprint '
        'proc_start_abstime proc_exit_abstime child_user_time child_system_time child_pkg_idle_wkups '
        'child_interrupt_wkups child_pageins child_elapsed_abstime diskio_bytesread diskio_byteswritten '
        'q_default q_maintenance q_background q_utility q_legacy q_user_initiated q_user_interactive '
        'billed_system_time serviced_system_time logical_writes lifetime_max_phys_footprint instructions cycles '
        'billed_energy serviced_energy interval_max_phys_footprint runnable_time flags user_ptime system_ptime '
        'pinstructions pcycles energy_nj penergy_nj secure_time_in_system secure_ptime_in_system neural_footprint '
        'lifetime_max_neural_footprint interval_max_neural_footprint').split()] + [('reserved', U64 * 9)]


class TaskInfo(ctypes.Structure):
    _fields_ = [(n, U64) for n in 'virtual_size resident_size total_user total_system threads_user threads_system'.split()] + [
        (n, ctypes.c_int32) for n in 'policy faults pageins cow_faults messages_sent messages_received syscalls_mach syscalls_unix csw threadnum numrunning priority'.split()]


class Timebase(ctypes.Structure):
    _fields_ = [('numer', ctypes.c_uint32), ('denom', ctypes.c_uint32)]


tb = Timebase()
lib.mach_timebase_info(ctypes.byref(tb))
TICK = tb.numer / tb.denom / 1e9  # seconds per mach tick

lib.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
lib.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_int]


def rusage(pid):
    r = RUsageV6()
    return r if lib.proc_pid_rusage(pid, 6, ctypes.byref(r)) == 0 else None


def threads(pid):
    t = TaskInfo()
    n = lib.proc_pidinfo(pid, 4, 0, ctypes.byref(t), ctypes.sizeof(t))
    return t.threadnum if n == ctypes.sizeof(t) else 0


def processes():
    """pid -> (ppid, executable, command line). The command line is what
    tells a language server run by node or python from any other."""
    out = subprocess.run(['ps', '-axww', '-o', 'pid=,ppid=,comm='], capture_output=True, text=True).stdout
    args = subprocess.run(['ps', '-axww', '-o', 'pid=,args='], capture_output=True, text=True).stdout
    cmd = {}
    for line in args.splitlines():
        parts = line.split(None, 1)
        if len(parts) == 2:
            cmd[int(parts[0])] = parts[1]
    procs = {}
    for line in out.splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3:
            pid = int(parts[0])
            procs[pid] = (int(parts[1]), parts[2], cmd.get(pid, parts[2]))
    return procs


SERVERS = ('sourcekit-lsp', 'sourcekitservice', 'pyright', 'pylsp', 'jedi-language-server', 'ruff server', ' ty server',
           'typescript-language-server', 'tsserver', 'vtsls', 'tsgo', 'eslint', 'language-server', 'languageserver',
           ' --lsp', 'rust-glancer')
BUILDS = ('swift-build', 'swift-frontend', 'swift-driver', 'swiftc', 'swift-package', 'xcbbuildservice', 'clang', '/ld',
          'ld64', 'make ', 'cmake')


def category(comm, args=''):
    c = comm.lower()
    a = args.lower()
    if 'webkit' in c:
        return 'web view (WebKit)'
    if 'jcef' in c or 'cef_server' in c:
        return 'web view (JCEF)'
    if 'rust-analyzer' in c:
        return 'rust-analyzer'
    if any(k in c for k in ('/cargo', 'rustc', 'build-script', 'build_script', 'rustup', 'clippy')):
        return 'cargo / rustc'
    if any(k in a for k in SERVERS) or 'analyzer' in c or 'language' in c or 'server' in c:
        return 'other language servers'
    if any(k in a for k in BUILDS):
        return 'builds'
    return None  # the app or its own helpers


def windows(pids):
    out = subprocess.run([os.path.join(BENCH, 'winwatch'), *map(str, pids)], capture_output=True, text=True).stdout.strip()
    return int(out or 0)


# A launch from the Dock's environment, not this shell's (whose variables,
# CARGO_TARGET_DIR among them, `open` would hand the app): each IDE reads the
# login shell's environment itself, as it does when started normally.
CLEAN_ENV = {k: os.environ[k] for k in ('HOME', 'USER', 'LOGNAME', 'SHELL', 'TMPDIR', 'SSH_AUTH_SOCK', '__CF_USER_TEXT_ENCODING') if k in os.environ}
CLEAN_ENV['PATH'] = '/usr/bin:/bin:/usr/sbin:/sbin'


def main():
    label, app, out_path = sys.argv[1:4]
    rest = sys.argv[4:]
    env = []
    while rest and rest[0] == '--env':
        env += ['--env', rest[1]]
        rest = rest[2:]
    args = rest[1:] if rest and rest[0] == '--' else rest
    exe_dir = os.path.join(app, 'Contents', 'MacOS')
    QUIET = float(os.environ.get('BENCH_QUIET', '0.10'))  # cores
    QUIET_FOR = float(os.environ.get('BENCH_QUIET_FOR', '10'))
    IDLE = float(os.environ.get('BENCH_IDLE', '60'))
    LIMIT = float(os.environ.get('BENCH_LIMIT', '600'))

    before = set(processes())
    t0 = time.monotonic()
    how = [*args] if os.environ.get('BENCH_DOC') else ['--args', *args]
    # -n: a new instance, beside any already running; but not for an app whose
    # own command-line tool (xed) would then start yet another instance.
    new = [] if os.environ.get('BENCH_SAME') else ['-n']
    subprocess.run(['open', *new, '-g' if os.environ.get('BENCH_BG') else '-F', *env, '-a', app, *how], check=True, env=CLEAN_ENV)
    root = None
    while root is None and time.monotonic() - t0 < 30:
        for pid, (ppid, comm, _) in processes().items():
            if pid not in before and comm.startswith(exe_dir):
                root = pid
                break
        time.sleep(0.05)
    if root is None:
        sys.exit('no process')

    seen = {}  # pid -> dict(last values, comm, parent)
    checks = []
    samples = []
    t_window = t_ready = None
    peak = 0
    peak_by_cat = {}
    last_cpu = None
    last_t = None
    idle_start = None
    while True:
        now = time.monotonic() - t0
        procs = processes()
        if root not in procs:
            print('the app exited', file=sys.stderr)
            break
        # Descendants of the root, and anything the root is responsible for.
        tree = {root}
        grew = True
        while grew:
            grew = False
            for pid, (ppid, _, _) in procs.items():
                if ppid in tree and pid not in tree:
                    tree.add(pid)
                    grew = True
        for pid in procs:
            if pid not in tree and pid not in before and responsible(pid) == root:
                tree.add(pid)
        live_cpu = 0.0
        foot = 0
        by_cat = {}
        nthreads = 0
        for pid in tree:
            r = rusage(pid)
            if r is None:
                continue
            comm, args = procs[pid][1], procs[pid][2]
            cat = category(comm, args) or ('app' if pid == root else 'app helpers')
            own = (r.user_time + r.system_time) * TICK
            child = (r.child_user_time + r.child_system_time) * TICK
            seen[pid] = dict(comm=comm, args=args[:300], cat=cat, parent=procs[pid][0], own=own, child=child,
                             energy=r.energy_nj / 1e9, wake=r.pkg_idle_wkups + r.interrupt_wkups,
                             written=r.diskio_byteswritten, read=r.diskio_bytesread, foot=r.phys_footprint)
            live_cpu += own + child
            foot += r.phys_footprint
            by_cat[cat] = by_cat.get(cat, 0) + r.phys_footprint
            nthreads += threads(pid)
        # CPU of processes that are gone and whose parent we don't count (or
        # isn't reaping them into its own child time): their last reading.
        gone_cpu = sum(v['own'] for pid, v in seen.items() if pid not in tree and v['parent'] not in tree)
        cpu = live_cpu + gone_cpu
        rate = (cpu - last_cpu) / (now - last_t) if last_cpu is not None and now > last_t else 0.0
        last_cpu, last_t = cpu, now
        if foot > peak:
            peak = foot
        for k, v in by_cat.items():
            peak_by_cat[k] = max(peak_by_cat.get(k, 0), v)
        if t_window is None and windows([root] + [p for p in tree if p != root]) > 0:
            t_window = now
            # The file, through the IDE's own command line (handed to the
            # copy just started), the same way for every IDE.
            if os.environ.get('BENCH_OPEN'):
                opened = open(out_path + '.open.log', 'w')
                subprocess.Popen(json.loads(os.environ['BENCH_OPEN']), stdout=opened, stderr=subprocess.STDOUT, env=CLEAN_ENV)
        # Frontmost, as a launch from the Dock would be (a covered window
        # may not draw); asked once its window is up, and again for a while
        # in case a splash screen or a second window comes first.
        if t_window is not None and now - t_window < 15 and int(now * 2) % 4 == 0:
            subprocess.run(['osascript', '-e', f'tell application "System Events" to set frontmost of (first process whose unix id is {root}) to true'],
                           capture_output=True)
        # Every few seconds: a display active and awake, and the IDE frontmost
        # (a run where either fails is flagged and not counted).
        if len(samples) % 10 == 0:
            disp = subprocess.run([os.path.join(BENCH, 'displays')], capture_output=True, text=True).stdout.split()
            front = subprocess.run(['osascript', '-e', 'tell application "System Events" to get unix id of first process whose frontmost is true'],
                                   capture_output=True, text=True).stdout.strip()
            checks.append(dict(t=round(now, 1), display=bool(disp) and disp[0] != '0' and disp[1] == 'awake', front=front == str(root)))
        samples.append(dict(t=round(now, 2), cpu_s=round(cpu, 3), rate=round(rate, 3), foot=foot,
                            by_cat=by_cat, procs=len(tree), threads=nthreads,
                            energy=round(sum(v['energy'] for v in seen.values()), 3),
                            wake=sum(v['wake'] for p, v in seen.items() if p in tree)))
        # Ready: once a window is up, the tree's average CPU over the last
        # QUIET_FOR seconds is under QUIET cores (an average, so a periodic
        # blip doesn't keep resetting it); ready from that stretch's start.
        if t_window is not None and t_ready is None and now - t_window >= QUIET_FOR:
            back = [x for x in samples if x['t'] >= now - QUIET_FOR]
            span = back[-1]['t'] - back[0]['t']
            if span >= QUIET_FOR * 0.9 and (back[-1]['cpu_s'] - back[0]['cpu_s']) / span < QUIET:
                t_ready = max(back[0]['t'], t_window)
                idle_start = len(samples) - 1
        if t_ready is not None and now - samples[idle_start]['t'] >= IDLE:
            break
        if now > LIMIT:
            print('limit reached', file=sys.stderr)
            break
        time.sleep(0.5)

    def at(t):
        return min(samples, key=lambda s: abs(s['t'] - t)) if t is not None else None

    result = dict(label=label, root=root, t_window=t_window, t_ready=t_ready, peak_footprint=peak,
                  peak_by_cat=peak_by_cat, samples=samples,
                  processes=sorted({(v['cat'], os.path.basename(v['comm'])) for v in seen.values()}),
                  commands=sorted({(v['cat'], v['args'][:200]) for v in seen.values()}),
                  disk_written=sum(v['written'] for v in seen.values()),
                  written_by=sorted(((v['written'], v['args'][:200]) for v in seen.values() if v['written']), reverse=True)[:12],
                  disk_read=sum(v['read'] for v in seen.values()), checks=checks,
                  display_ok=all(c['display'] for c in checks),
                  front_ok=all(c['front'] for c in checks if t_window is not None and c['t'] > t_window + 3))
    if t_ready is not None:
        r = at(t_ready)
        idle = samples[idle_start:]
        dt = idle[-1]['t'] - idle[0]['t']
        result.update(
            cpu_to_ready=r['cpu_s'], energy_to_ready=r['energy'], footprint_ready=r['foot'], by_cat_ready=r['by_cat'],
            threads_ready=r['threads'], procs_ready=r['procs'],
            idle_cpu=(idle[-1]['cpu_s'] - idle[0]['cpu_s']) / dt if dt else None,
            idle_watts=(idle[-1]['energy'] - idle[0]['energy']) / dt if dt else None,
            idle_wakeups=(idle[-1]['wake'] - idle[0]['wake']) / dt if dt else None,
            footprint_idle_end=idle[-1]['foot'], by_cat_idle_end=idle[-1]['by_cat'])
    with open(out_path, 'w') as f:
        json.dump(result, f, indent=1)

    # Quit: the app, then anything of its still running (exact pids only).
    if not os.environ.get('BENCH_KEEP'):
        tree_now = [p for p in seen if p in processes()]
        try:
            os.kill(root, 15)
        except ProcessLookupError:
            pass
        for _ in range(60):
            if root not in processes():
                break
            time.sleep(0.5)
        left = processes()
        for pid in tree_now:
            # Everything counted for this IDE, XPC services included (launchd
            # keeps those alive after the app quits, and a later launch could
            # reuse them uncounted): the same pid running the same program.
            if pid in left and pid != root and left[pid][1] == seen[pid]['comm']:
                try:
                    os.kill(pid, 15)
                except ProcessLookupError:
                    pass
        if root in processes():
            os.kill(root, 9)
    print(json.dumps({k: result.get(k) for k in ('label', 'display_ok', 'front_ok', 't_window', 't_ready', 'peak_footprint', 'footprint_ready', 'cpu_to_ready', 'idle_cpu', 'idle_watts', 'idle_wakeups')}))


main()
