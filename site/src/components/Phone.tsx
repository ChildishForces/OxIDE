import type { JSX } from 'react';

/**
 * An iPhone running OxIDE's app: a screenshot (public/screenshots/home/phone.jpg)
 * in a phone's black edge. The camera's cutout is drawn, as screenshots
 * leave it out.
 */
export function Phone({ className = '' }: { className?: string }): JSX.Element {
  return (
    <div className={`relative w-[290px] max-w-full rounded-[50px] bg-black p-[9px] shadow-window ring-1 ring-white/20 ${className}`}>
      <img
        src="/screenshots/home/phone.jpg"
        alt="A Claude Code session in OxIDE's iPhone app: the change it made to hello.rs, that all 14 tests pass, and a card asking whether it may push a branch, with Push and Cancel buttons"
        width={804}
        height={1748}
        loading="lazy"
        className="block h-auto w-full rounded-[41px]"
      />
      <span aria-hidden className="absolute left-1/2 top-[19px] h-[21px] w-[74px] -translate-x-1/2 rounded-full bg-black" />
    </div>
  );
}
