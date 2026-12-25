// The server of the benchmarks. Prints its address when it listens.
//
//   /big?mb=<n>   a JSON list of about that size
//   anything else a small JSON object
import { createServer } from 'node:http';

const small = JSON.stringify({ id: 7, name: 'Ada', tags: ['a', 'b'], nested: { ok: true, score: 1.5 } });
const lists = new Map();
const list = (mb) => {
  if (!lists.has(mb)) {
    const row = (i) => JSON.stringify({ id: i, name: `name ${i}`, email: `user${i}@example.com`, active: i % 2 === 0, score: i / 7 });
    const rows = [];
    for (let size = 0; size < mb * 1e6; size += rows.at(-1).length + 1) rows.push(row(rows.length));
    lists.set(mb, Buffer.from(`[${rows}]`));
  }
  return lists.get(mb);
};

const server = createServer((request, response) => {
  request.resume().on('end', () => {
    const url = new URL(request.url, 'http://localhost');
    const body = url.pathname === '/big' ? list(Number(url.searchParams.get('mb'))) : small;
    response.writeHead(200, { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(body) }).end(body);
  });
});
server.listen(0, '127.0.0.1', () => console.log(`http://127.0.0.1:${server.address().port}`));
