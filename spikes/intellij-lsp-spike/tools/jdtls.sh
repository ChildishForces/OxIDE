#!/bin/sh
# JDT LS for the comparison: its own config and workspace per project.
WS="$HOME/.cache/oxide-spike/jdtls-work/$(basename "$1")"; mkdir -p "$WS"; rm -rf "$WS/config"; cp -R ${JDTLS:-$HOME/.cache/oxide-spike/jdtls}/config_mac_arm "$WS/config"
exec /opt/homebrew/opt/openjdk/bin/java -Declipse.application=org.eclipse.jdt.ls.core.id1 -Dosgi.bundles.defaultStartLevel=4 -Declipse.product=org.eclipse.jdt.ls.core.product -Dlog.level=WARN -Xmx1g --add-modules=ALL-SYSTEM --add-opens java.base/java.util=ALL-UNNAMED --add-opens java.base/java.lang=ALL-UNNAMED -jar ${JDTLS:-$HOME/.cache/oxide-spike/jdtls}/plugins/org.eclipse.equinox.launcher_1.8.0.v20260804-1928.jar -configuration "$WS/config" -data "$WS/data"
