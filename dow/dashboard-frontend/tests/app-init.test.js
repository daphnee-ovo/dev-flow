const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '..', 'app.js'), 'utf8');

test('initial SSE subscription starts while initial data requests are pending', async () => {
  const pendingFetches = [];
  let eventSourceUrl;
  const nav = { addEventListener() {} };
  const context = vm.createContext({
    console,
    document: {
      querySelectorAll() { return []; },
      querySelector() { return nav; },
      getElementById() { return { classList: { add() {}, remove() {} } }; },
    },
    window: { location: { hash: '' }, addEventListener() {} },
    fetch(url) {
      return new Promise((resolve) => pendingFetches.push({ url, resolve }));
    },
    EventSource: class {
      constructor(url) {
        eventSourceUrl = url;
      }
      addEventListener() {}
    },
  });

  vm.runInContext(source, context, { filename: 'app.js' });
  await new Promise(setImmediate);

  assert.equal(pendingFetches.length, 4, 'initial data requests should still be pending');
  assert.equal(eventSourceUrl, '/api/v1/events');

  for (const { url, resolve } of pendingFetches) {
    const body = url.endsWith('/status') ? {} : { items: [] };
    resolve({ json: async () => body });
  }
  await new Promise(setImmediate);
});
