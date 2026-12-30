/** The group's anchor on the documentation's first page (`/docs#editing`). */
export function groupAnchor(title: string): string {
  return title
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, '-')
    .replace(/^-|-$/g, '');
}
