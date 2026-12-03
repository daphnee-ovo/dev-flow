// ─── Util ───
function esc(s) {
  if (!s) return '';
  return s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}

// 保存 container 内所有 .files-section 的 open 状态
function saveDetailsState(container) {
  const state = new Set();
  container.querySelectorAll('.files-section[open]').forEach(d => {
    const item = d.closest('[id]');
    if (item) state.add(item.id);
  });
  return state;
}

// 恢复 .files-section 的 open 状态
function restoreDetailsState(container, state) {
  if (!state || state.size === 0) return;
  state.forEach(id => {
    const el = container.querySelector(`#${CSS.escape(id)} .files-section`);
    if (el) el.setAttribute('open', '');
  });
}

// ─── Confirmation Modal ───
function showConfirmModal({ title, message, confirmLabel, danger, onConfirm }) {
  const existing = document.querySelector('.confirm-modal-backdrop');
  if (existing) existing.remove();

  const backdrop = document.createElement('div');
  backdrop.className = 'confirm-modal-backdrop';
  backdrop.innerHTML = `
    <div class="confirm-modal">
      <h4 class="confirm-modal-title">${esc(title)}</h4>
      <p class="confirm-modal-message">${esc(message)}</p>
      <div class="confirm-modal-actions">
        <button class="confirm-modal-btn cancel">Cancel</button>
        <button class="confirm-modal-btn confirm ${danger ? 'danger' : ''}">${esc(confirmLabel)}</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);

  // Animate in
  requestAnimationFrame(() => backdrop.classList.add('visible'));

  const close = () => {
    backdrop.classList.remove('visible');
    setTimeout(() => backdrop.remove(), 200);
  };

  backdrop.querySelector('.cancel').addEventListener('click', close);
  backdrop.addEventListener('click', (e) => { if (e.target === backdrop) close(); });
  backdrop.querySelector('.confirm').addEventListener('click', () => {
    close();
    onConfirm();
  });

  // Escape key
  const onKey = (e) => { if (e.key === 'Escape') { close(); document.removeEventListener('keydown', onKey); } };
  document.addEventListener('keydown', onKey);
}

// ─── Action API ───
async function performAction(url, { successMsg, body, method } = {}) {
  try {
    const opts = { method: method || 'POST' };
    if (body) {
      opts.headers = { 'Content-Type': 'application/json' };
      opts.body = JSON.stringify(body);
    }
    const resp = await fetch(url, opts);
    const data = resp.status === 204 ? {} : await resp.json();
    if (!resp.ok) {
      showToast(data.message || data.error || 'Action failed', 'error');
      return false;
    }
    if (successMsg) showToast(successMsg, 'success');
    return true;
  } catch (e) {
    showToast('Network error: ' + e.message, 'error');
    return false;
  }
}

function showToast(message, type) {
  const existing = document.querySelectorAll('.toast');
  existing.forEach(t => t.remove());

  const toast = document.createElement('div');
  toast.className = `toast toast-${type}`;
  toast.textContent = message;
  document.body.appendChild(toast);
  requestAnimationFrame(() => toast.classList.add('visible'));
  setTimeout(() => {
    toast.classList.remove('visible');
    setTimeout(() => toast.remove(), 200);
  }, 3000);
}

// ─── Home View ───
let homeInitialized = false;
let selectedItemId = null;
const graphFilters = { status: 'active', priority: 'all', search: '', showImplicitDependencies: true };
let graphSearchTimer = null;

function itemMatchesGraphSearch(item) {
  const query = graphFilters.search.trim().toLocaleLowerCase();
  if (!query) return true;
  const searchable = `${item.id || ''} ${item.title || ''}`.toLocaleLowerCase();
  return searchable.includes(query);
}

// Called by graph.js when a node is clicked
function selectItemFromGraph(taskId) {
  selectedItemId = taskId;
  if (appData) renderHomeItems(appData);
}

function renderHomeItems(data) {
  const items = [
    ...data.tasks.map(t => ({ ...t, kind: 'task' })),
    ...data.issues.filter(i => i.status === 'open').map(i => ({ ...i, kind: 'issue', priority: i.severity })),
  ].sort((a, b) => a.id.localeCompare(b.id));
  const visibleItems = items.filter(itemMatchesGraphSearch);
  const panel = document.getElementById('items-panel');
  const homeFilesOpen = panel.querySelector('.item-detail-overlay .files-section[open]') !== null;
  const itemsHtml = visibleItems.map(item => {
    const color = item.kind === 'task' ? (colorMap[item.priority] || 'var(--color-edge)') : (colorMap[item.severity] || 'var(--color-edge)');
    return `<li data-item-id="${item.id}"><span class="dot" style="background:${color}"></span><span class="id">${item.id}</span>${esc(item.title)}</li>`;
  }).join('');
  const emptyMessage = graphFilters.search.trim() ? 'No matching tasks or issues' : 'All clear';

  panel.innerHTML = `<h3>Tasks</h3><ul class="item-list">${itemsHtml || `<li class="empty-state" role="status">${emptyMessage}</li>`}</ul>`;

  if (selectedItemId) {
    const item = visibleItems.find(i => i.id === selectedItemId);
    if (item) {
      const overlay = document.createElement('div');
      overlay.className = 'item-detail-overlay';
      overlay.innerHTML = `
        <button class="back-btn" id="back-to-list">← Back</button>
        <h4>${esc(item.title)}</h4>
        <div class="meta-row">
          <span class="badge badge-${(item.priority||'P1').toLowerCase()}">${item.priority}</span>
          <span class="badge" style="background:var(--color-surface-alt)">${item.complexity || 'S'}</span>
          <span class="badge" style="background:var(--color-surface-alt)">${item.status}</span>
        </div>
        ${item.kind === 'task' && item.refs.length ? `<div class="refs">Sources and requirements:<ul>${item.refs.map(ref => `<li>${esc(ref)}</li>`).join('')}</ul></div>` : ''}
        ${(item.depends_on||[]).length ? `<div style="font-size:12px;color:var(--color-text-muted);margin:8px 0;">Depends: ${item.depends_on.map(esc).join(', ')}</div>` : ''}
        ${renderFilesSection(item)}
        ${renderTestSection(item)}
        ${(item.done_when||[]).length ? '<ul class="done-list">' + item.done_when.map(d => `<li>${esc(d)}</li>`).join('') + '</ul>' : ''}
      `;
      panel.appendChild(overlay);
      if (homeFilesOpen) {
        const fs = overlay.querySelector('.files-section');
        if (fs) fs.setAttribute('open', '');
        const ts = overlay.querySelectorAll('.files-section')[1];
        if (ts) ts.setAttribute('open', '');
      }
      overlay.querySelector('#back-to-list').addEventListener('click', () => {
        selectedItemId = null;
        renderHomeItems(data);
      });
    } else {
      selectedItemId = null;
    }
  }

  panel.querySelectorAll('.item-list li[data-item-id]').forEach(li => {
    li.addEventListener('click', () => {
      selectedItemId = li.dataset.itemId;
      renderHomeItems(data);
    });
  });
}

function renderHomeGraph(data, options = {}) {
  const query = graphFilters.search.trim();
  const filteredTasks = data.tasks.filter(t => {
    if (graphFilters.status === 'active' && t.status === 'done') return false;
    if (graphFilters.status === 'closed' && t.status !== 'done') return false;
    if (graphFilters.priority !== 'all' && t.priority !== graphFilters.priority) return false;
    return true;
  });
  const filteredIssues = data.issues.filter(i => {
    if (graphFilters.status === 'active' && i.status === 'closed') return false;
    if (graphFilters.status === 'closed' && i.status !== 'closed') return false;
    if (graphFilters.priority !== 'all' && i.severity !== graphFilters.priority) return false;
    return true;
  });
  const resultCount = [...filteredTasks, ...filteredIssues].filter(itemMatchesGraphSearch).length;
  const resultCountEl = document.getElementById('graph-result-count');
  if (resultCountEl) resultCountEl.textContent = query ? `${resultCount} found` : `${resultCount} items`;

  renderGraph(document.getElementById('graph-panel'), filteredTasks, filteredIssues, {
    showImplicitDependencies: graphFilters.showImplicitDependencies,
    fitToView: options.fitToView === true,
    searchQuery: query,
    emptyMessage: query ? 'No tasks or issues match your search and filters' : 'No tasks or issues match the current filters',
  });
}

function renderHome(data) {
  const el = document.getElementById('view-home');

  if (graphSearchTimer !== null) {
    clearTimeout(graphSearchTimer);
    graphSearchTimer = null;
  }

  if (!homeInitialized) {
    el.innerHTML = `
      <div class="home-layout">
        <div class="sidebar">
          <div class="panel" id="status-panel"></div>
          <div class="panel" id="items-panel"></div>
        </div>
        <div class="graph-area">
          <div class="filter-bar graph-filter-bar" id="graph-filters"></div>
          <div class="graph-container" id="graph-panel"></div>
        </div>
      </div>
    `;
    homeInitialized = true;
  }

  // Status (simplified — name/phase already in nav)
  const s = data.status;
  document.getElementById('status-panel').innerHTML = `
    <h3>Overview</h3>
    <div class="status-item"><span class="label">Version</span><span class="value">${s.version || '—'}</span></div>
    <div class="status-item"><span class="label">Tasks</span><span class="value">${data.tasks.filter(t=>t.status==='done').length}/${data.tasks.length}</span></div>
    <div class="status-item"><span class="label">Issues</span><span class="value">${data.issues.filter(i=>i.status==='open').length} open</span></div>
    <div class="status-item"><span class="label">Updated</span><span class="value">${s.updated || '—'}</span></div>
  `;

  renderHomeItems(data);

  // Graph filters
  const gfEl = document.getElementById('graph-filters');
  gfEl.innerHTML = `
    <div class="filter-group">
      <span class="filter-label">Status</span>
      <button class="filter-btn ${graphFilters.status === 'all' ? 'active' : ''}" data-gf="status" data-value="all">All</button>
      <button class="filter-btn ${graphFilters.status === 'active' ? 'active' : ''}" data-gf="status" data-value="active">Active</button>
      <button class="filter-btn ${graphFilters.status === 'closed' ? 'active' : ''}" data-gf="status" data-value="closed">Closed</button>
    </div>
    <div class="filter-group">
      <span class="filter-label">Priority</span>
      <button class="filter-btn ${graphFilters.priority === 'all' ? 'active' : ''}" data-gf="priority" data-value="all">All</button>
      <button class="filter-btn ${graphFilters.priority === 'P0' ? 'active' : ''}" data-gf="priority" data-value="P0">P0</button>
      <button class="filter-btn ${graphFilters.priority === 'P1' ? 'active' : ''}" data-gf="priority" data-value="P1">P1</button>
      <button class="filter-btn ${graphFilters.priority === 'P2' ? 'active' : ''}" data-gf="priority" data-value="P2">P2</button>
    </div>
    <label class="graph-search-control" for="graph-task-search">
      <span class="filter-label">Find task</span>
      <input id="graph-task-search" type="search" value="${esc(graphFilters.search)}" placeholder="ID or title" aria-label="Search tasks and issues by ID or title">
    </label>
    <label class="graph-implicit-toggle">
      <input id="show-implicit-dependencies" type="checkbox" ${graphFilters.showImplicitDependencies ? 'checked' : ''}>
      <span>Show inferred dependencies</span>
    </label>
    <span class="graph-result-count" id="graph-result-count" aria-live="polite"></span>
  `;
  gfEl.querySelectorAll('.filter-btn[data-gf]').forEach(btn => {
    btn.addEventListener('click', () => {
      graphFilters[btn.dataset.gf] = btn.dataset.value;
      renderHome(data);
    });
  });

  const searchInput = gfEl.querySelector('#graph-task-search');
  searchInput.addEventListener('input', () => {
    graphFilters.search = searchInput.value;
    if (graphSearchTimer !== null) clearTimeout(graphSearchTimer);
    graphSearchTimer = setTimeout(() => {
      graphSearchTimer = null;
      renderHomeItems(data);
      renderHomeGraph(data, { fitToView: true });
    }, 100);
  });

  const implicitToggle = gfEl.querySelector('#show-implicit-dependencies');
  implicitToggle.addEventListener('change', () => {
    graphFilters.showImplicitDependencies = implicitToggle.checked;
    renderHomeGraph(data);
  });

  renderHomeGraph(data);
}

// ─── Docs View ───
function renderDocs(data) {
  const el = document.getElementById('view-docs');
  const docs = data.docs;
  const docList = [
    { key: 'brainstorm', label: 'Brainstorm' },
    { key: 'prd', label: 'PRD' },
    { key: 'spec', label: 'SPEC' },
  ].filter(d => docs[d.key] && docs[d.key].exists);

  if (docList.length === 0) {
    el.innerHTML = '<div class="docs-empty">No documents available yet.</div>';
    return;
  }

  const activeDoc = el.dataset.activeDoc || docList[0].key;
  // If activeDoc no longer exists, fall back
  const validActive = docList.find(d => d.key === activeDoc) ? activeDoc : docList[0].key;

  const navHtml = docList.map(d =>
    `<button class="${d.key === validActive ? 'active' : ''}" data-doc="${d.key}">${d.label}</button>`
  ).join('');

  const doc = docs[validActive];
  let contentHtml;
  if (doc && doc.exists && doc.content) {
    marked.setOptions({ breaks: true, gfm: true });
    contentHtml = `<div class="docs-content">${marked.parse(doc.content)}</div>`;
  } else {
    contentHtml = `<div class="docs-empty">Document is empty.</div>`;
  }

  el.innerHTML = `<div class="docs-nav">${navHtml}</div>${contentHtml}`;

  // Highlight code blocks
  el.querySelectorAll('pre code').forEach(block => {
    if (window.hljs) hljs.highlightElement(block);
  });

  // Doc nav click
  el.querySelectorAll('.docs-nav button').forEach(btn => {
    btn.addEventListener('click', () => {
      el.dataset.activeDoc = btn.dataset.doc;
      renderDocs(data);
    });
  });
}

// ─── Tasks View ───
const taskFilters = { priority: 'all', status: 'all' };

function renderTasks(data) {
  const el = document.getElementById('view-tasks');
  const openState = saveDetailsState(el);
  const tasks = data.tasks.filter(t => {
    if (taskFilters.priority !== 'all' && t.priority !== taskFilters.priority) return false;
    if (taskFilters.status !== 'all' && t.status !== taskFilters.status) return false;
    return true;
  });

  const groups = { pending: [], in_progress: [], done: [] };
  tasks.forEach(t => {
    const g = groups[t.status] || groups.pending;
    g.push(t);
  });
  const sortById = (a, b) => a.id.localeCompare(b.id);
  groups.pending.sort(sortById);
  groups.in_progress.sort(sortById);
  groups.done.sort(sortById);

  const filterBarHtml = `
    <div class="filter-bar">
      <div class="filter-group">
        <span class="filter-label">Priority</span>
        <button class="filter-btn ${taskFilters.priority === 'all' ? 'active' : ''}" data-filter="priority" data-value="all">All</button>
        <button class="filter-btn ${taskFilters.priority === 'P0' ? 'active' : ''}" data-filter="priority" data-value="P0">P0</button>
        <button class="filter-btn ${taskFilters.priority === 'P1' ? 'active' : ''}" data-filter="priority" data-value="P1">P1</button>
        <button class="filter-btn ${taskFilters.priority === 'P2' ? 'active' : ''}" data-filter="priority" data-value="P2">P2</button>
      </div>
      <div class="filter-group">
        <span class="filter-label">Status</span>
        <button class="filter-btn ${taskFilters.status === 'all' ? 'active' : ''}" data-filter="status" data-value="all">All</button>
        <button class="filter-btn ${taskFilters.status === 'in_progress' ? 'active' : ''}" data-filter="status" data-value="in_progress">In Progress</button>
        <button class="filter-btn ${taskFilters.status === 'pending' ? 'active' : ''}" data-filter="status" data-value="pending">Pending</button>
        <button class="filter-btn ${taskFilters.status === 'done' ? 'active' : ''}" data-filter="status" data-value="done">Done</button>
      </div>
    </div>
  `;

  const kanbanHtml = `
    <div class="kanban">
      ${renderKanbanCol('In Progress', groups.in_progress)}
      ${renderKanbanCol('Pending', groups.pending)}
      ${renderKanbanCol('Done', groups.done)}
    </div>
  `;

  const sortedTasks = [...tasks].sort(sortById);
  const detailHtml = sortedTasks.map(t => `
    <div class="detail-item ${t.status === 'done' ? 'status-done' : ''}" id="detail-${t.id}">
      <div class="detail-header">
        <h4><span class="task-id">${t.id}</span>${esc(t.title)}</h4>
        <div class="detail-actions">
          ${t.status === 'done'
            ? `<button class="action-btn action-reopen" data-id="${t.id}" data-kind="task" data-action="reopen">Reopen</button>`
            : `<button class="action-btn action-done" data-id="${t.id}" data-kind="task" data-action="done">Done</button>
               <button class="action-btn action-reopen" data-id="${t.id}" data-kind="task" data-action="remove">Remove</button>`
          }
        </div>
      </div>
      <div class="meta">
        ${renderEditableBadge(t.id, 'task', 'priority', t.priority || 'P1', ['P0', 'P1', 'P2'])}
        ${renderEditableBadge(t.id, 'task', 'complexity', t.complexity || 'S', ['S', 'M', 'L'])}
        ${renderEditableBadge(t.id, 'task', 'type', t.type || 'feat', ['feat', 'fix', 'refactor', 'docs', 'perf', 'test', 'style'])}
      </div>
      ${t.refs.length ? `<div class="refs">Sources and requirements:<ul>${t.refs.map(ref => `<li>${esc(ref)}</li>`).join('')}</ul></div>` : ''}
      ${(t.depends_on||[]).length ? `<div class="deps">← ${t.depends_on.map(esc).join(', ')}</div>` : ''}
      ${renderFilesSection(t)}
      ${renderTestSection(t)}
      ${(t.done_when||[]).length ? '<ul class="done-when">' + t.done_when.map(d => `<li>${esc(d)}</li>`).join('') + '</ul>' : ''}
    </div>
  `).join('');

  el.innerHTML = `<div class="tasks-layout">
    ${filterBarHtml}
    ${kanbanHtml}
    <div class="detail-section">${detailHtml}</div>
  </div>`;

  el.querySelectorAll('.filter-btn').forEach(btn => {
    btn.addEventListener('click', () => {
      taskFilters[btn.dataset.filter] = btn.dataset.value;
      renderTasks(data);
    });
  });

  el.querySelectorAll('.kanban-card').forEach(card => {
    card.addEventListener('click', () => {
      el.querySelectorAll('.detail-item.highlighted').forEach(d => d.classList.remove('highlighted'));
      const target = document.getElementById('detail-' + card.dataset.id);
      if (target) {
        target.classList.add('highlighted');
        target.scrollIntoView({ behavior: 'smooth', block: 'center' });
      }
    });
  });

  bindKanbanToggles(el);
  bindActionButtons(el);
  restoreDetailsState(el, openState);
}

// ─── Issues View ───
const issueFilters = { severity: 'all', status: 'all' };

function renderIssues(data) {
  const el = document.getElementById('view-issues');
  const openState = saveDetailsState(el);
  const issues = data.issues.filter(i => {
    if (issueFilters.severity !== 'all' && i.severity !== issueFilters.severity) return false;
    if (issueFilters.status !== 'all') {
      if (issueFilters.status === 'open' && i.status !== 'open' && i.status !== 'in_progress') return false;
      if (issueFilters.status === 'in_progress' && i.status !== 'in_progress') return false;
      if (issueFilters.status === 'closed' && i.status !== 'closed') return false;
    }
    return true;
  });

  const groups = { in_progress: [], open: [], closed: [] };
  issues.forEach(i => { (groups[i.status] || groups.open).push(i); });
  const sortById = (a, b) => a.id.localeCompare(b.id);
  groups.in_progress.sort(sortById);
  groups.open.sort(sortById);
  groups.closed.sort(sortById);

  const filterBarHtml = `
    <div class="filter-bar">
      <div class="filter-group">
        <span class="filter-label">Severity</span>
        <button class="filter-btn ${issueFilters.severity === 'all' ? 'active' : ''}" data-filter="severity" data-value="all">All</button>
        <button class="filter-btn ${issueFilters.severity === 'P0' ? 'active' : ''}" data-filter="severity" data-value="P0">P0</button>
        <button class="filter-btn ${issueFilters.severity === 'P1' ? 'active' : ''}" data-filter="severity" data-value="P1">P1</button>
        <button class="filter-btn ${issueFilters.severity === 'P2' ? 'active' : ''}" data-filter="severity" data-value="P2">P2</button>
      </div>
      <div class="filter-group">
        <span class="filter-label">Status</span>
        <button class="filter-btn ${issueFilters.status === 'all' ? 'active' : ''}" data-filter="status" data-value="all">All</button>
        <button class="filter-btn ${issueFilters.status === 'in_progress' ? 'active' : ''}" data-filter="status" data-value="in_progress">In Progress</button>
        <button class="filter-btn ${issueFilters.status === 'open' ? 'active' : ''}" data-filter="status" data-value="open">Open</button>
        <button class="filter-btn ${issueFilters.status === 'closed' ? 'active' : ''}" data-filter="status" data-value="closed">Closed</button>
      </div>
    </div>
  `;

  const kanbanHtml = `
    <div class="kanban">
      ${renderIssueKanbanCol('In Progress', groups.in_progress)}
      ${renderIssueKanbanCol('Open', groups.open)}
      ${renderIssueKanbanCol('Closed', groups.closed)}
    </div>
  `;

  const sortedIssues = [...issues].sort(sortById);
  const detailHtml = sortedIssues.map(i => `
    <div class="detail-item ${i.status === 'closed' ? 'status-done' : ''}" id="detail-${i.id}">
      <div class="detail-header">
        <h4><span class="task-id">${i.id}</span>${esc(i.title)}</h4>
        <div class="detail-actions">
          ${i.status === 'closed'
            ? `<button class="action-btn action-reopen" data-id="${i.id}" data-kind="issue" data-action="reopen">Reopen</button>`
            : `<button class="action-btn action-close" data-id="${i.id}" data-kind="issue" data-action="close">Close</button>
               <button class="action-btn action-reopen" data-id="${i.id}" data-kind="issue" data-action="remove">Remove</button>`
          }
        </div>
      </div>
      <div class="meta">
        ${renderEditableBadge(i.id, 'issue', 'severity', i.severity || 'P1', ['P0', 'P1', 'P2'])}
      </div>
      ${i.description ? `<div class="docs-content" style="font-size:13px;margin-top:8px;color:var(--color-text);">${marked.parse(i.description)}</div>` : ''}
      ${renderIssueFiles(i)}
    </div>
  `).join('');

  el.innerHTML = `<div class="tasks-layout">
    ${filterBarHtml}
    ${kanbanHtml}
    <div class="detail-section">${detailHtml || '<div class="docs-empty">No issues</div>'}</div>
  </div>`;

  el.querySelectorAll('.filter-btn').forEach(btn => {
    btn.addEventListener('click', () => {
      issueFilters[btn.dataset.filter] = btn.dataset.value;
      renderIssues(data);
    });
  });

  el.querySelectorAll('.kanban-card').forEach(card => {
    card.addEventListener('click', () => {
      el.querySelectorAll('.detail-item.highlighted').forEach(d => d.classList.remove('highlighted'));
      const target = document.getElementById('detail-' + card.dataset.id);
      if (target) {
        target.classList.add('highlighted');
        target.scrollIntoView({ behavior: 'smooth', block: 'center' });
      }
    });
  });

  bindKanbanToggles(el);
  bindActionButtons(el);
  restoreDetailsState(el, openState);
}

// ─── Helpers ───
const KANBAN_FOLD_LIMIT = 5;

function renderKanbanCol(title, tasks) {
  const bgMap = { P0: 'var(--color-p0-soft)', P1: 'var(--color-p1-soft)', P2: 'var(--color-p2-soft)' };
  const cards = tasks.map((t, i) => {
    const color = colorMap[t.priority] || 'var(--color-edge)';
    const bg = bgMap[t.priority] || 'var(--color-surface-alt)';
    const hidden = i >= KANBAN_FOLD_LIMIT ? ' kanban-card-hidden' : '';
    return `<div class="kanban-card${hidden}" style="border-color:${color};background:${bg}" data-id="${t.id}">
      <div class="card-id">${t.id} · ${t.complexity || 'S'}</div>
      <div class="card-title">${esc(t.title)}</div>
    </div>`;
  }).join('');
  const empty = tasks.length === 0 ? '<div class="kanban-empty">No items</div>' : '';
  const toggle = tasks.length > KANBAN_FOLD_LIMIT
    ? `<button class="kanban-toggle" data-expanded="false">Show ${tasks.length - KANBAN_FOLD_LIMIT} more ▾</button>`
    : '';
  return `<div class="kanban-col"><h4>${title} <span class="count">${tasks.length}</span></h4>${cards}${empty}${toggle}</div>`;
}

function renderIssueKanbanCol(title, issues) {
  const bgMap = { P0: 'var(--color-p0-soft)', P1: 'var(--color-p1-soft)', P2: 'var(--color-p2-soft)' };
  const cards = issues.map((i, idx) => {
    const color = colorMap[i.severity] || 'var(--color-edge)';
    const bg = bgMap[i.severity] || 'var(--color-surface-alt)';
    const hidden = idx >= KANBAN_FOLD_LIMIT ? ' kanban-card-hidden' : '';
    return `<div class="kanban-card${hidden}" style="border-color:${color};background:${bg}" data-id="${i.id}">
      <div class="card-id">${i.id}</div>
      <div class="card-title">${esc(i.title)}</div>
    </div>`;
  }).join('');
  const empty = issues.length === 0 ? '<div class="kanban-empty">No items</div>' : '';
  const toggle = issues.length > KANBAN_FOLD_LIMIT
    ? `<button class="kanban-toggle" data-expanded="false">Show ${issues.length - KANBAN_FOLD_LIMIT} more ▾</button>`
    : '';
  return `<div class="kanban-col"><h4>${title} <span class="count">${issues.length}</span></h4>${cards}${empty}${toggle}</div>`;
}

function renderFilesSection(t) {
  const files = t.files || {};
  const create = files.create || [];
  const modify = files.modify || [];
  const total = create.length + modify.length;
  if (total === 0) return '';

  let inner = '';
  if (modify.length) inner += `<div class="files-group"><span class="files-label">modify:</span> ${modify.join(', ')}</div>`;
  if (create.length) inner += `<div class="files-group"><span class="files-label">create:</span> ${create.join(', ')}</div>`;

  return `<details class="files-section"><summary>files (${total})</summary>${inner}</details>`;
}

function renderTestSection(t) {
  const test = t.test || [];
  if (!test.length) return '';
  const entries = test.map((entry) => `<div class="files-group"><span class="files-label">test:</span> ${esc(entry)}</div>`).join('');
  return `<details class="files-section"><summary>test (${test.length})</summary>${entries}</details>`;
}

function renderIssueFiles(i) {
  const files = i.files || {};
  const modify = files.modify || [];
  const create = files.create || [];
  const total = modify.length + create.length;
  if (total === 0) return '';

  let inner = '';
  if (modify.length) inner += `<div class="files-group"><span class="files-label">modify:</span> ${modify.join(', ')}</div>`;
  if (create.length) inner += `<div class="files-group"><span class="files-label">create:</span> ${create.join(', ')}</div>`;

  return `<details class="files-section"><summary>files (${total})</summary>${inner}</details>`;
}

function bindKanbanToggles(container) {
  container.querySelectorAll('.kanban-toggle').forEach(btn => {
    btn.addEventListener('click', () => {
      const col = btn.closest('.kanban-col');
      const isExpanded = col.classList.toggle('kanban-col-expanded');
      const count = col.querySelectorAll('.kanban-card-hidden').length;
      btn.textContent = isExpanded ? 'Show less ▴' : `Show ${count} more ▾`;
    });
  });
}

function bindActionButtons(container) {
  container.querySelectorAll('.action-btn').forEach(btn => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const { id, kind, action } = btn.dataset;

      if ((kind === 'task' || kind === 'issue') && (action === 'reopen' || action === 'remove')) {
        const url = `/api/v1/${kind}s/${encodeURIComponent(id)}`;
        try {
          const resp = await fetch(`${url}/${action === 'reopen' ? 'reopen-preview' : 'remove-preview'}`);
          const impact = await resp.json();
          if (!resp.ok) {
            showToast(impact.message || 'Could not load preview', 'error');
            return;
          }
          const message = action === 'reopen'
            ? (kind === 'task' ? `Reopen ${impact.id}: ${impact.title}?\nFile: ${impact.file}` : impact.impact)
            : `Remove ${impact.id}: ${impact.title}?\nRenumber: ${impact.renumber.map(r => `${r.from} → ${r.to}`).join(', ') || 'none'}${kind === 'task' ? `\nDependency updates: ${impact.depends_on_updates.join(', ') || 'none'}` : ''}`;
          showConfirmModal({
            title: action === 'reopen' ? `Reopen ${kind}` : `Remove ${kind}`,
            message,
            confirmLabel: action === 'reopen' ? 'Reopen' : 'Remove',
            danger: true,
            onConfirm: async () => {
              if (action === 'reopen') {
                await performAction(url, { method: 'PATCH', body: { status: kind === 'task' ? 'pending' : 'open', confirm: impact.confirm_token }, successMsg: `${id} reopened` });
              } else {
                await performAction(`${url}?confirm=${encodeURIComponent(impact.confirm_token)}`, { method: 'DELETE', successMsg: `${id} removed` });
              }
            },
          });
        } catch (error) {
          showToast('Network error: ' + error.message, 'error');
        }
        return;
      }

      // Issue close: may need fix input
      if (kind === 'issue' && action === 'close') {
        // Find the issue data to check if fix field exists
        const issue = appData && appData.issues.find(i => i.id === id);
        showIssueCloseModal(id, issue);
        return;
      }

      const actionLabels = {
        done: { title: 'Mark as Done', msg: `Mark ${id} as done?`, label: 'Done', danger: false },
        reopen: { title: 'Reopen', msg: `Reopen ${id}? This will move it back to pending/open.`, label: 'Reopen', danger: true },
        close: { title: 'Close Issue', msg: `Close ${id}?`, label: 'Close', danger: false },
      };
      const cfg = actionLabels[action];
      if (!cfg) return;

      showConfirmModal({
        title: cfg.title,
        message: cfg.msg,
        confirmLabel: cfg.label,
        danger: cfg.danger,
        onConfirm: async () => {
          if (action === 'done' || action === 'reopen') {
            const newStatus = action === 'done' ? 'done' : 'pending';
            const url = `/api/v1/${kind}s/${encodeURIComponent(id)}`;
            await performAction(url, {
              successMsg: `${id} ${action} successful`,
              body: { status: newStatus },
              method: 'PATCH',
            });
          }
        },
      });
    });
  });

  // Editable badge click
  container.querySelectorAll('.editable-badge').forEach(badge => {
    badge.addEventListener('click', (e) => {
      e.stopPropagation();
      const { id, kind, field } = badge.dataset;
      const wrapper = badge.closest('.editable-badge-wrapper');
      const picker = wrapper.querySelector('.badge-picker');
      // Toggle picker
      const wasOpen = picker.classList.contains('visible');
      // Close all other pickers first
      document.querySelectorAll('.badge-picker.visible').forEach(p => p.classList.remove('visible'));
      if (!wasOpen) picker.classList.add('visible');
    });
  });

  // Badge picker option click
  container.querySelectorAll('.badge-picker-option').forEach(opt => {
    opt.addEventListener('click', async (e) => {
      e.stopPropagation();
      const { id, kind, field, value } = opt.dataset;
      const picker = opt.closest('.badge-picker');
      picker.classList.remove('visible');
      const url = `/api/v1/${kind}s/${encodeURIComponent(id)}`;
      await performAction(url, {
        successMsg: `${id} ${field} updated to ${value}`,
        body: { [field]: value },
        method: 'PATCH',
      });
    });
  });

  // Close pickers when clicking elsewhere
  document.addEventListener('click', () => {
    document.querySelectorAll('.badge-picker.visible').forEach(p => p.classList.remove('visible'));
  });
}

function showIssueCloseModal(id, issue) {
  if (issue && typeof issue.fix === 'string' && issue.fix.trim()) {
    showConfirmModal({
      title: 'Close issue',
      message: `Close ${id}?`,
      confirmLabel: 'Close',
      danger: false,
      onConfirm: async () => {
        await performAction(`/api/v1/issues/${encodeURIComponent(id)}`, {
          successMsg: `${id} closed`,
          body: { status: 'closed' },
          method: 'PATCH',
        });
      },
    });
    return;
  }
  const existing = document.querySelector('.confirm-modal-backdrop');
  if (existing) existing.remove();

  const backdrop = document.createElement('div');
  backdrop.className = 'confirm-modal-backdrop';
  backdrop.innerHTML = `
    <div class="confirm-modal">
      <h4 class="confirm-modal-title">Close Issue</h4>
      <p class="confirm-modal-message">Describe how ${esc(id)} was fixed:</p>
      <textarea class="confirm-modal-input" placeholder="Fix description..." rows="3"></textarea>
      <div class="confirm-modal-actions">
        <button class="confirm-modal-btn cancel">Cancel</button>
        <button class="confirm-modal-btn confirm">Close Issue</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);
  requestAnimationFrame(() => backdrop.classList.add('visible'));

  const textarea = backdrop.querySelector('textarea');
  textarea.focus();

  const close = () => {
    backdrop.classList.remove('visible');
    setTimeout(() => backdrop.remove(), 200);
  };

  backdrop.querySelector('.cancel').addEventListener('click', close);
  backdrop.addEventListener('click', (e) => { if (e.target === backdrop) close(); });
  backdrop.querySelector('.confirm').addEventListener('click', async () => {
    const fixText = textarea.value.trim();
    if (!fixText) {
      textarea.classList.add('input-error');
      textarea.placeholder = 'Fix description is required';
      return;
    }
    close();
    const url = `/api/v1/issues/${encodeURIComponent(id)}`;
    await performAction(url, {
      successMsg: `${id} closed`,
      body: { status: 'closed', fix: fixText },
      method: 'PATCH',
    });
  });

  const onKey = (e) => { if (e.key === 'Escape') { close(); document.removeEventListener('keydown', onKey); } };
  document.addEventListener('keydown', onKey);
}

function renderEditableBadge(id, kind, field, current, options) {
  const badgeClass = field === 'priority' || field === 'severity'
    ? `badge badge-${(current || 'P1').toLowerCase()} editable-badge`
    : 'badge editable-badge';
  const style = field === 'priority' || field === 'severity' ? '' : 'style="background:var(--color-surface-alt)"';

  const optionsHtml = options.map(opt => {
    const activeClass = opt === current ? 'active' : '';
    return `<button class="badge-picker-option ${activeClass}" data-id="${id}" data-kind="${kind}" data-field="${field}" data-value="${opt}">${opt}</button>`;
  }).join('');

  return `<span class="editable-badge-wrapper">
    <span class="${badgeClass}" ${style} data-id="${id}" data-kind="${kind}" data-field="${field}">${current} ▾</span>
    <span class="badge-picker">${optionsHtml}</span>
  </span>`;
}
