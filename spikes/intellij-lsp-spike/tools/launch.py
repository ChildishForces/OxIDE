#!/usr/bin/env python3
"""Launch the IntelliJ platform headless from product-info.json (spike).
Usage: launch.py <ideaIC dir> <home dir> [extra -D...] -- <command args...>"""
import json, os, sys, subprocess
ide, home = sys.argv[1], sys.argv[2]
rest = sys.argv[3:]
extra, args = (rest[:rest.index('--')], rest[rest.index('--')+1:]) if '--' in rest else ([], rest)
info = json.load(open(os.path.join(ide, 'product-info.json')))
mac = [l for l in info['launch'] if l['os'] == 'macOS'][0]
cp = ':'.join(os.path.join(ide, 'lib', j) for j in mac['bootClassPathJarNames'])
jvm = [a.replace('$APP_PACKAGE', ide).replace('/amd64', '/aarch64') for a in mac['additionalJvmArguments']]
jvm = [a for a in jvm if a != '-Dsplash=true']
vmopts = [l.strip() for l in open(os.path.join(ide, mac['vmOptionsFilePath'])) if l.strip() and not l.startswith('#')]
java = os.path.join(os.environ['IDEA_JDK'], 'bin', 'java')
props = os.path.join(home, 'idea.properties')
cmd = [java, *vmopts, *jvm, '-Djava.awt.headless=true', f'-Didea.properties.file={props}', '-Dide.browser.jcef.enabled=false', *extra, '-cp', cp, mac['mainClass'], *args]
os.execv(java, cmd)
