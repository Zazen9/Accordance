// serves the capture page and stores what it captures, so browser SDP lands in
// tools/fixtures/inputs without copying it by hand. local only: binds 127.0.0.1
import { join } from 'path';

const root = import.meta.dir;
const inputs = join(root, '..', 'fixtures', 'inputs');
const NAME = /^[a-z0-9-]+$/;

Bun.serve({
  hostname: '127.0.0.1',
  port: Number(process.env.PORT ?? 8765),
  async fetch(req) {
    const { pathname } = new URL(req.url);

    if (req.method === 'POST' && pathname.startsWith('/save/')) {
      const name = pathname.slice('/save/'.length);

      if (!NAME.test(name)) return new Response('bad name', { status: 400 });

      const body = await req.json();

      await Bun.write(join(inputs, `${name}.json`), JSON.stringify(body, null, 2) + '\n');

      return new Response('saved');
    }

    if (req.method === 'GET' && pathname.startsWith('/inputs/')) {
      const name = pathname.slice('/inputs/'.length).replace(/\.json$/, '');

      if (!NAME.test(name)) return new Response('bad name', { status: 400 });

      const file = Bun.file(join(inputs, `${name}.json`));

      return (await file.exists()) ? new Response(file) : new Response('missing', { status: 404 });
    }

    if (pathname === '/') return new Response(Bun.file(join(root, 'index.html')));

    return new Response('not found', { status: 404 });
  }
});

console.log('sdp capture listening');
