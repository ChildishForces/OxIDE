#!/usr/bin/env python3
"""Drive the spike server over LSP and time it: drive.py <root> <file> <launch args...>"""
import json, os, subprocess, sys, threading, time, queue, re
root, path = sys.argv[1], sys.argv[2]
cmd = sys.argv[3:]
t0 = time.time()
p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open('/tmp/oxide-lsp-stderr.log', 'w'))
q = queue.Queue()
def reader():
    while True:
        h = b''
        while not h.endswith(b'\r\n\r\n'):
            c = p.stdout.read(1)
            if not c: q.put(None); return
            h += c
        n = int(re.search(rb'Content-Length: (\d+)', h).group(1))
        q.put(json.loads(p.stdout.read(n)))
threading.Thread(target=reader, daemon=True).start()
import atexit
atexit.register(lambda: p.poll() is None and p.kill())
seq = [0]
def send(method, params, notify=False):
    msg = {'jsonrpc': '2.0', 'method': method, 'params': params}
    if not notify:
        seq[0] += 1; msg['id'] = seq[0]
    b = json.dumps(msg).encode()
    p.stdin.write(b'Content-Length: %d\r\n\r\n' % len(b) + b); p.stdin.flush()
    return seq[0]
pushed = []  # publishDiagnostics, as they come
def wait(i, timeout=600):
    end = time.time() + timeout
    while time.time() < end:
        m = q.get(timeout=end - time.time())
        if m is None: raise SystemExit('server exited')
        if m.get('method') == 'textDocument/publishDiagnostics': pushed.append(m['params'])
        if m.get('id') == i and 'method' not in m: return m
        if 'method' in m and 'id' in m:  # a request from the server
            b = json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'result': None}).encode()
            p.stdin.write(b'Content-Length: %d\r\n\r\n' % len(b) + b); p.stdin.flush()
def rss():
    out = subprocess.run(['ps', '-o', 'rss=', '-p', str(p.pid)], capture_output=True, text=True).stdout.strip()
    return f'{int(out)//1024} MB' if out else '?'
def check(r):
    if 'result' not in r: print('ERROR', json.dumps(r)[:1500]); raise SystemExit(1)
    return r
def stamp(what): print(f'{time.time()-t0:7.1f}s  {what}   rss {rss()}', flush=True)
uri = 'file://' + os.path.realpath(path)
text = open(path).read()
init = {'processId': os.getpid(), 'rootUri': 'file://' + os.path.realpath(root), 'capabilities': {}}
if os.environ.get('DRIVE_FOLDERS'):
    init['workspaceFolders'] = [{'uri': 'file://' + os.path.realpath(root), 'name': os.path.basename(root)}]
r = check(wait(send('initialize', init)))
stamp('initialized')
send('initialized', {}, True)
if os.environ.get('DRIVE_CONFIG'):
    send('workspace/didChangeConfiguration', {'settings': None}, True)
send('textDocument/didOpen', {'textDocument': {'uri': uri, 'languageId': {'kt': 'kotlin', 'kts': 'kotlin'}.get(path.rsplit('.', 1)[-1], 'java'), 'version': 1, 'text': text}}, True)
lines = text.split('\n')
def at(word, after=0):
    for i, l in enumerate(lines):
        if word in l: return {'line': i, 'character': l.index(word) + after}
PULL = bool(r['result']['capabilities'].get('diagnosticProvider'))
def push_diagnostics(after, timeout=300):
    """The first non-empty publishDiagnostics for uri after `after` pushes."""
    end = time.time() + timeout
    while time.time() < end:
        for d in pushed[after:]:
            if os.path.realpath(d['uri'].replace('file://', '')) == os.path.realpath(path) and d['diagnostics']:
                return {'result': {'items': d['diagnostics']}}
        try:
            m = q.get(timeout=0.2)
        except Exception:
            continue
        if m is None: raise SystemExit('server exited')
        if m.get('method') == 'textDocument/publishDiagnostics': pushed.append(m['params'])
        elif 'method' in m and 'id' in m:
            b = json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'result': None}).encode()
            p.stdin.write(b'Content-Length: %d\r\n\r\n' % len(b) + b); p.stdin.flush()
    raise SystemExit('no diagnostics pushed')
def diagnostics(retry_for=180):
    """Pulled diagnostics; a server still importing answers with none, so
    ask again (every 0.5 s) until some come or the time's up."""
    if not PULL:
        return push_diagnostics(0)
    end = time.time() + retry_for
    while True:
        r = check(wait(send('textDocument/diagnostic', {'textDocument': {'uri': uri}})))
        if r['result'].get('items') or time.time() > end:
            return r
        time.sleep(0.5)
t = time.time(); r = diagnostics()
stamp(f'first diagnostics ({time.time()-t:.1f}s): ' + '; '.join(f"{d['range']['start']['line']+1}: {d['message'][:70]}" for d in r['result']['items']))
t = time.time(); r = diagnostics() if PULL else {'result': {'items': []}}
stamp(f'diagnostics again ({(time.time()-t)*1000:.0f} ms): {len(r["result"]["items"])}')
cl = [i for i, l in enumerate(lines) if re.fullmatch(r'\s*\w+\.', l)][0]
pos = {'line': cl, 'character': len(lines[cl])}
for k in range(2):
    t = time.time(); r = check(wait(send('textDocument/completion', {'textDocument': {'uri': uri}, 'position': pos})))
    items = r['result'] if isinstance(r['result'], list) else r['result']['items']
    stamp(f'completion ({(time.time()-t)*1000:.0f} ms): {len(items)}: ' + ', '.join(i['label'] for i in items[:8]))
t = time.time(); r = check(wait(send('textDocument/definition', {'textDocument': {'uri': uri}, 'position': at(next(w for w in ('Greeter(', 'getGreeting()', 'new Cart(') if w in text), 5 if 'new Cart(' in text else 2)})))
stamp(f'definition ({(time.time()-t)*1000:.0f} ms): {r["result"]}')
if at('String[]'):
    r = check(wait(send('textDocument/definition', {'textDocument': {'uri': uri}, 'position': at('String[]', 2)})))
    stamp(f'definition of String: {r["result"]}')
t = time.time(); r = check(wait(send('textDocument/hover', {'textDocument': {'uri': uri}, 'position': at(next(w for w in ('greet()', 'ImmutableList.of', 'assertEquals(1') if w in text), 2)})))
stamp(f'hover ({(time.time()-t)*1000:.0f} ms): {(r["result"] or {}).get("contents", {}).get("value", "")[:160]!r}')
# An edit: fix the error, diagnostics again.
fixed = text.replace('int n = g.greet();', 'String n = g.greet();').replace('boolean wrong', 'String wrong').replace('String n = cart', 'int n = cart')
send('textDocument/didChange', {'textDocument': {'uri': uri, 'version': 2}, 'contentChanges': [{'text': fixed}]}, True)
n_before = len(pushed)
t = time.time(); r = check(wait(send('textDocument/diagnostic', {'textDocument': {'uri': uri}}))) if PULL else push_diagnostics(n_before)
stamp(f'after an edit ({(time.time()-t)*1000:.0f} ms): ' + '; '.join(f"{d['range']['start']['line']+1}: {d['message'][:60]}" for d in r['result']['items']))
if os.environ.get('DRIVE_LATE'):
    # Diagnostics again later: a server importing in the background may
    # only then know the project.
    time.sleep(float(os.environ['DRIVE_LATE']))
    send('textDocument/didChange', {'textDocument': {'uri': uri, 'version': 3}, 'contentChanges': [{'text': text}]}, True)
    r = check(wait(send('textDocument/diagnostic', {'textDocument': {'uri': uri}})))
    stamp('late diagnostics: ' + '; '.join(f"{d['range']['start']['line']+1}: {d['message'][:70]}" for d in r['result']['items']))
wait(send('shutdown', None)); send('exit', None, True)
try: p.wait(20)
except Exception: p.kill()
stamp('done')
