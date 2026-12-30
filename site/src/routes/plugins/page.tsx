import type { OssidoPage } from '@ossido-labs/ossido/types';

import { ArtPanel, CodeChip, MoreLink } from '../../components/art.tsx';
import { PageHead } from '../../components/PageHead.tsx';
import { GlassLink } from '../../components/GlassLink.tsx';
import { Panel, PanelRow, Tag } from '../../components/ui.tsx';

/** What a plugin can add, in the words of Writing a plugin (docs/plugins): by whether it takes code. */
const KINDS: ReadonlyArray<{ title: string; body: string; items: ReadonlyArray<{ title: string; body: string }> }> = [
  {
    title: 'With no code',
    body: 'Files in its folder, named in plugin.toml.',
    items: [
      {
        title: 'Languages',
        body: 'A tree-sitter grammar and its queries, for highlighting, folding, structure and ⌥Enter rewrites, with a file icon and a language server.',
      },
      { title: 'Themes', body: "Listed in Settings after OxIDE's own." },
      { title: 'Keymaps', body: 'Shortcuts to choose in Settings ▸ Keymap, two-stroke ones included.' },
      { title: 'Translations', body: "OxIDE's menus, dialogs and settings in another language." },
    ],
  },
  {
    title: 'With code',
    body: 'A WebAssembly component, in Rust or any language that builds one.',
    items: [
      {
        title: 'Inspections',
        body: "Problems in a file, with quick fixes. They're in Settings ▸ Editor ▸ Inspections and work like OxIDE's own: severities, suppression, Inspect Code and all.",
      },
      {
        title: 'Actions',
        body: 'Commands that edit one file or several, from the menus, Find Action, Generate, the toolbar, and the context menus of the editor and Project view.',
      },
      {
        title: 'Code colouring',
        body: "Styles over a file's own highlighting, in colours you can change in Settings ▸ Editor ▸ Color Scheme.",
      },
    ],
  },
];

/** The examples in OxIDE's repository, under plugins/. */
const EXAMPLES: ReadonlyArray<{ title: string; body: string; folder: string }> = [
  {
    title: 'Zig',
    body: 'A language with no code: highlighting, folding, structure and comments, and the zls language server if you have it.',
    folder: 'lang-zig',
  },
  {
    title: 'Rainbow Brackets',
    body: 'Colours brackets by how deeply they nest, leaving those in strings and comments alone.',
    folder: 'rainbow-brackets',
  },
  {
    title: 'Text Tools',
    body: 'Finds TODO and FIXME comments, and adds actions such as Sort Lines and Trim Trailing Whitespace.',
    folder: 'text-tools',
  },
];

/** What code in a plugin is held to. */
const LIMITS: ReadonlyArray<{ title: string; body: string }> = [
  {
    title: "It sees what it's handed",
    body: "Code in a plugin can't open files, use the network or start programs. It gets the text it needs, and gives back its answer.",
  },
  {
    title: "It can't hold you up",
    body: "It runs in the background, with a few seconds for each call and 256 MB of memory. Past either, it's stopped, and OxIDE carries on.",
  },
  {
    title: 'Language servers ask first',
    body: "Before a plugin's language server runs, OxIDE shows you its command. It asks again if the command or the plugin's version changes.",
  },
];

/** Plugins, and the marketplace to come. */
const PluginsPage: OssidoPage<'/plugins'> = () => {
  return (
    <main className="mx-auto max-w-page px-page py-20">
      <PageHead
        title="Plugins · OxIDE"
        description="What OxIDE's plugins can add: languages, themes, keymaps, translations, inspections, actions and code colouring. How to write one, and the marketplace to come."
      />

      <Tag>Marketplace coming soon</Tag>
      <h1 className="mt-5 type-page text-white">Plugins</h1>
      <p className="mt-4 type-lead max-w-measure text-ox-dim">
        A marketplace for finding and installing OxIDE's plugins is on its way. Until then, you can write your own and
        install it from disk.
      </p>
      <p className="mt-3 type-lead max-w-measure text-ox-dim">
        The plugin interface is young but growing: it's at version 1.4, and code built for an earlier 1.x still loads.
        Reading a whole project, running programs and adding tool windows are still to come.
      </p>

      <Panel className="mt-12 grid lg:grid-cols-2">
        <ArtPanel art="plugins" className="flex min-h-[300px] items-center justify-center p-8">
          <CodeChip title="my-plugin/">
            <span className="text-ox-dim">├ </span>plugin.toml{'\n'}
            <span className="text-ox-dim">├ </span>grammar/lang.wasm{'\n'}
            <span className="text-ox-dim">├ </span>queries/*.scm{'\n'}
            <span className="text-ox-dim">├ </span>icons/lang.svg{'\n'}
            <span className="text-ox-dim">├ </span>themes/*.toml{'\n'}
            <span className="text-ox-dim">└ </span>
            <span className="text-code-name">plugin.wasm</span>
          </CodeChip>
        </ArtPanel>
        <div className="flex flex-col justify-center gap-5 p-8 lg:p-12">
          <h2 className="type-feature text-white">
            A plugin is a folder
          </h2>
          <p className="type-lead text-ox-dim">
            What it is and what it adds goes in <code className="font-mono text-[0.9em] text-ox-label">plugin.toml</code>;
            its code, if it has any, is a WebAssembly component. Zip the folder into a{' '}
            <code className="font-mono text-[0.9em] text-ox-label">.oxideplugin</code> file to share it, and install one
            with <span className="text-ox-label">Settings ▸ Plugins ▸ Install from Disk…</span>
          </p>
          <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
            <GlassLink href="/docs/plugins">Writing a plugin</GlassLink>
            <MoreLink href="/docs/plugin-interface">The plugin interface (WIT)</MoreLink>
          </div>
        </div>
      </Panel>

      <h2 className="mt-20 type-feature text-white">What a plugin can add</h2>
      <div className="mt-8 grid gap-x-14 gap-y-12 lg:grid-cols-2">
        {KINDS.map((kind) => (
          <section key={kind.title}>
            <h3 className="type-item text-white">{kind.title}</h3>
            <p className="mt-1 text-ox-dim">{kind.body}</p>
            <dl className="mt-5">
              {kind.items.map((item) => (
                <div key={item.title} className="grid gap-x-6 gap-y-1 border-t border-ox-line-soft py-4 sm:grid-cols-[130px_1fr]">
                  <dt className="font-medium text-ox-text">{item.title}</dt>
                  <dd className="leading-relaxed text-ox-dim">{item.body}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>

      <h2 className="mt-20 type-feature text-white">What keeps them in check</h2>
      <PanelRow items={LIMITS} className="mt-6" />

      <h2 className="mt-20 type-feature text-white">Three to start from</h2>
      <p className="mt-3 max-w-measure leading-relaxed text-ox-dim">
        They're in OxIDE's repository, to read, copy or zip and install. They don't come with the app.
      </p>
      <div className="mt-8 grid gap-x-14 gap-y-10 md:grid-cols-3">
        {EXAMPLES.map((example) => (
          <div key={example.folder}>
            <h3 className="type-item text-ox-text">{example.title}</h3>
            <p className="mb-3 mt-2 leading-relaxed text-ox-dim">{example.body}</p>
            <MoreLink href={`https://github.com/ChildishForces/OxIDE/tree/main/plugins/${example.folder}`}>
              See its source
            </MoreLink>
          </div>
        ))}
      </div>

      <h2 className="mt-20 type-feature text-white">Keeping track of them</h2>
      <div className="mt-4 grid gap-x-14 gap-y-4 leading-relaxed text-ox-dim lg:grid-cols-2">
        <p>
          <span className="text-ox-label">Settings ▸ Plugins</span> shows who publishes each plugin, its license and its
          homepage, with a switch to turn it on or off. A plugin can need other plugins, or certain versions of OxIDE. If
          something's missing, it doesn't load, and the page says why.
        </p>
        <p>
          A project can name the plugins it needs in{' '}
          <code className="font-mono text-[0.9em] text-ox-label">.oxide/plugins.toml</code>, shared with everyone who works on
          it. When someone opens it, OxIDE tells them which are missing or turned off.
        </p>
      </div>
    </main>
  );
};

export default PluginsPage;
