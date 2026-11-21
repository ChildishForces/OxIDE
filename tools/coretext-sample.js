// Native (AppKit / Core Text) text sample for D-069: the same lines, font,
// size, colours and scale as `render-spike`'s `text-sample` binary.
// osascript -l JavaScript tools/coretext-sample.js out.png [size] [scale]
ObjC.import('AppKit');
function run(argv) {
  const out = argv[0] || 'coretext-sample.png';
  const size = parseFloat(argv[1] || '13');
  const scale = parseFloat(argv[2] || '2');
  const lines = [
    'fn list(&self, q: &ListQuery) -> Vec<Todo> {',
    '    let todos = self.todos.read().unwrap();',
    '    out.sort_by(|a, b| a.title.cmp(&b.title)); // 0O1lI|',
    'The quick brown fox jumps over the lazy dog 0123456789',
  ];
  const W = 620, H = 20 + lines.length * size * 1.5;
  const rep = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(
    null, Math.round(W * scale), Math.round(H * scale), 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
  rep.size = $.NSMakeSize(W, H);
  const ctx = $.NSGraphicsContext.graphicsContextWithBitmapImageRep(rep);
  $.NSGraphicsContext.saveGraphicsState;
  $.NSGraphicsContext.setCurrentContext(ctx);
  const rgb = (h) => $.NSColor.colorWithSRGBRedGreenBlueAlpha(((h >> 16) & 255) / 255, ((h >> 8) & 255) / 255, (h & 255) / 255, 1);
  rgb(0x2b2b2b).setFill;
  $.NSRectFill($.NSMakeRect(0, 0, W, H));
  let font = $.NSFont.fontWithNameSize('JetBrainsMono-Regular', size);
  if (!font || font.isNil()) font = $.NSFont.fontWithNameSize('JetBrains Mono', size);
  const attrs = $.NSDictionary.dictionaryWithObjectsForKeys(
    $([font, rgb(0xa9b7c6)]),
    $([$.NSFontAttributeName, $.NSForegroundColorAttributeName]));
  const asc = font.ascender, desc = -font.descender, lh = size * 1.5;
  for (let i = 0; i < lines.length; i++) {
    // Same line box as ours: top at 10 + i*lh, text centred by line height.
    const top = 10 + i * lh + (lh - (asc + desc)) / 2;
    const y = H - top - (asc + desc); // AppKit's origin is bottom-left
    $(lines[i]).drawAtPointWithAttributes($.NSMakePoint(10, y), attrs);
  }
  $.NSGraphicsContext.restoreGraphicsState;
  const png = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}));
  png.writeToFileAtomically(out, true);
  return 'wrote ' + out + ' (font ' + font.fontName.js + ')';
}
