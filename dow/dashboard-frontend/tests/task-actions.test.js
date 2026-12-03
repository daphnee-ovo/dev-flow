const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '..', 'views.js'), 'utf8');

test('task details render each source separately and escape requirement text', () => {
  const container = { innerHTML: '', querySelectorAll() { return []; } };
  const context = vm.createContext({
    colorMap: {},
    document: { getElementById() { return container; }, addEventListener() {} },
  });
  vm.runInContext(source, context, { filename: 'views.js' });
  context.renderTasks({ tasks: [{
    id: 'TASK-T001', title: 'Example', status: 'pending', priority: 'P1',
    refs: ['SPEC-AC-001', 'user-request', 'Keep <script> & quotes "safe"'],
  }] });
  assert.match(container.innerHTML, /<li>SPEC-AC-001<\/li><li>user-request<\/li>/);
  assert.match(container.innerHTML, /Keep &lt;script&gt; &amp; quotes &quot;safe&quot;/);
});

for (const action of ['remove', 'reopen']) {
  test(`task ${action} displays its preview and uses its confirmation token`, async () => {
    const button = {
      dataset: { id: 'TASK-T001', kind: 'task', action },
      addEventListener(_type, callback) { this.click = callback; },
    };
    const container = {
      querySelectorAll(selector) { return selector === '.action-btn' ? [button] : []; },
    };
    const requests = [];
    let modal;
    let operation;
    const context = vm.createContext({
      document: { addEventListener() {} },
      fetch: async (url) => {
        requests.push(url);
        return {
          ok: true,
          json: async () => ({ id: 'TASK-T001', title: 'Example', file: 'task.md',
            confirm_token: 'token', renumber: [{ from: 'TASK-T002', to: 'TASK-T001' }],
            depends_on_updates: ['TASK-T002'] }),
        };
      },
    });
    vm.runInContext(source, context, { filename: 'views.js' });
    context.showConfirmModal = (options) => { modal = options; };
    context.performAction = async (url, options) => { operation = { url, options }; };
    context.bindActionButtons(container);
    await button.click({ stopPropagation() {} });
    assert.equal(requests[0], `/api/v1/tasks/TASK-T001/${action}-preview`);
    assert.match(modal.message, /Example/);
    if (action === 'remove') {
      assert.match(modal.message, /TASK-T002 → TASK-T001/);
      assert.match(modal.message, /Dependency updates: TASK-T002/);
    } else {
      assert.match(modal.message, /File: task.md/);
    }
    await modal.onConfirm();
    if (action === 'remove') {
      assert.equal(operation.url, '/api/v1/tasks/TASK-T001?confirm=token');
      assert.equal(operation.options.method, 'DELETE');
    } else {
      assert.equal(operation.url, '/api/v1/tasks/TASK-T001');
      assert.equal(operation.options.method, 'PATCH');
      assert.equal(operation.options.body.status, 'pending');
      assert.equal(operation.options.body.confirm, 'token');
    }
  });
}
