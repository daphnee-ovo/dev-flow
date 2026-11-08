const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

const viewsSource = fs.readFileSync(path.join(__dirname, '..', 'views.js'), 'utf8');

test('selecting a graph node updates its details without re-rendering the graph', () => {
  const context = vm.createContext({ appData: {} });
  vm.runInContext(viewsSource, context, { filename: 'views.js' });

  let graphRenderCount = 0;
  let itemRenderCount = 0;
  context.renderHome = () => { graphRenderCount += 1; };
  context.renderHomeItems = () => { itemRenderCount += 1; };

  vm.runInContext("selectItemFromGraph('TASK-T001')", context);

  assert.equal(vm.runInContext('selectedItemId', context), 'TASK-T001');
  assert.equal(itemRenderCount, 1);
  assert.equal(graphRenderCount, 0);
});
