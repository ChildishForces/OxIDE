import type { Release } from '@ossido-labs/ossido/types';

/** `0.2.0 alpha`. */
export function versionLabel(release: Release): string {
  return release.channel ? `${release.version} ${release.channel}` : release.version;
}

/** `82 MB`. */
export function sizeLabel(bytes: number): string {
  const mb = bytes / 1_000_000;
  return mb >= 10 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}

/** `0.2.0 alpha · Apple Silicon · macOS 14.0 or later · 82 MB`. */
export function releaseCaption(release: Release): string {
  return `${versionLabel(release)} · ${release.architecture} · macOS ${release.minimum_macos} or later · ${sizeLabel(release.size)}`;
}
