import { readFileSync, writeFileSync } from 'node:fs';
import { load } from 'cheerio';
import release from '../src/data/release.json' with { type: 'json' };

// Cloudflare mistakes the package specifier for an email address. Mark just
// that text after syntax highlighting, keeping script and clipboard data intact.
const spec = `rexafs@${release.version}`;
const marked = `<!--email_off-->${spec}<!--/email_off-->`;

export default {
  name: 'rexafs-package-versions',
  hooks: {
    'astro:build:done'({ assets }) {
      for (const file of [...assets.values()].flat()) {
        if (!file.pathname.endsWith('.html')) continue;
        let html = readFileSync(file, 'utf8');
        if (!html.includes(spec)) continue;
        const $ = load(html, { sourceCodeLocationInfo: true });
        // Edit from the end so offsets in the original HTML stay valid.
        const locations = $('main p, main code, main code span').contents().toArray()
          .filter(node => node.type === 'text' && node.data.includes(spec))
          .map(node => node.sourceCodeLocation)
          .sort((a, b) => b.startOffset - a.startOffset);
        for (const { startOffset, endOffset } of locations) {
          const text = html.slice(startOffset, endOffset).replaceAll(spec, marked);
          html = html.slice(0, startOffset) + text + html.slice(endOffset);
        }
        if (locations.length) writeFileSync(file, html);
      }
    },
  },
};
