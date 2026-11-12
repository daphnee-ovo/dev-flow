const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '..', 'views.js'), 'utf8');

for (const action of ['remove', 'reopen']) {
  test(`issue ${action} displays its preview and uses its confirmation token`, async () => {
    const button = {
      dataset: { id: 'ISSUE-I001', kind: 'issue', action },
      addEventListener(_type, callback) { this.click = callback; },
    };
    const container = {
      querySelectorAll(selector) { return selector === '.action-btn' ? [button] : []; },
    };
    let modal;
    let operation;
    const requests = [];
    const context = vm.createContext({
      document: { addEventListener() {} },
      fetch: async (url) => {
        requests.push(url);
        return {
          ok: true,
          json: async () => ({ id: 'ISSUE-I001', title: 'Example',
            impact: 'Reopening ISSUE-I001 will change its status from closed to open',
            confirm_token: 'token', renumber: [{ from: 'ISSUE-I002', to: 'ISSUE-I001' }] }),
        };
      },
    });
    vm.runInContext(source, context, { filename: 'views.js' });
    context.showConfirmModal = (options) => { modal = options; };
    context.performAction = async (url, options) => { operation = { url, options }; };
    context.bindActionButtons(container);
    await button.click({ stopPropagation() {} });
    assert.equal(requests[0], `/api/v1/issues/ISSUE-I001/${action}-preview`);
    if (action === 'remove') {
      assert.match(modal.message, /Example/);
      assert.match(modal.message, /ISSUE-I002 → ISSUE-I001/);
    } else {
      assert.match(modal.message, /status from closed to open/);
    }
    await modal.onConfirm();
    if (action === 'remove') {
      assert.equal(operation.url, '/api/v1/issues/ISSUE-I001?confirm=token');
      assert.equal(operation.options.method, 'DELETE');
    } else {
      assert.equal(operation.url, '/api/v1/issues/ISSUE-I001');
      assert.equal(operation.options.method, 'PATCH');
      assert.equal(operation.options.body.status, 'open');
      assert.equal(operation.options.body.confirm, 'token');
    }
  });
}

test('closing an issue with a recorded fix asks for confirmation', async () => {
  let modal;
  let operation;
  const context = vm.createContext({});
  vm.runInContext(source, context, { filename: 'views.js' });
  context.showConfirmModal = (options) => { modal = options; };
  context.performAction = async (url, options) => { operation = { url, options }; };
  context.showIssueCloseModal('ISSUE-I001', { fix: 'resolved' });
  assert.match(modal.message, /ISSUE-I001/);
  await modal.onConfirm();
  assert.equal(operation.url, '/api/v1/issues/ISSUE-I001');
  assert.equal(operation.options.method, 'PATCH');
  assert.equal(operation.options.body.status, 'closed');
});
