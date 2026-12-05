'use strict';

// Visual Directory Picker (reused by Access Control) & File Manager.
// Strictly uses DOM node creation + textContent for XSS safety.

let filesPath = '~';
let filesShowHidden = false;
let filesLoading = false;

function formatFileSize(bytes) {
  if (bytes == null || bytes < 0) return '';
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + ' KB';
  if (bytes < 1024 * 1024 * 1024) return (bytes / (1024 * 1024)).toFixed(1) + ' MB';
  return (bytes / (1024 * 1024 * 1024)).toFixed(2) + ' GB';
}

// Reusable visual folder browser modal for Access Control allowed_dirs & launch flows.
function openDirPickerModal(initialPath, onPick, onCancel) {
  let curPath = initialPath || '/';
  let ticket = 0;

  const box = el('div', { className: 'dir-picker-box' });
  const pathBar = el('div', { className: 'dir-picker-path', text: curPath });
  const errEl = el('div', { className: 'form-error', hidden: true });
  const listEl = el('div', { className: 'dir-picker-list' });

  const roots = el('div', { className: 'folder-actions' },
    ...['/', '~', '/opt', '/srv', '/var/www', '/home'].map(root =>
      button(root, () => load(root))
    )
  );

  const manualInput = el('input', {
    type: 'text',
    placeholder: '/srv/projects/app',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'Go to path'
  });
  manualInput.onkeydown = e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      if (manualInput.value.trim()) load(manualInput.value.trim());
    }
  };
  const goBtn = button('Go', () => { if (manualInput.value.trim()) load(manualInput.value.trim()); });
  const manualRow = el('div', { className: 'dir-add-row' }, manualInput, goBtn);

  const pickBtn = button('✓ Select this folder', () => {
    if (onPick) onPick(curPath);
  });
  pickBtn.className = 'primary';

  const backBtn = button('Cancel', () => {
    if (onCancel) onCancel();
    else dialog.close();
  });
  backBtn.className = 'secondary';

  async function load(p) {
    const seq = ++ticket;
    errEl.hidden = true;
    listEl.replaceChildren(el('div', { className: 'sb-empty-hint', text: 'Loading…' }));
    try {
      const res = await apiReq('GET', 'dirs?' + new URLSearchParams({ host: 'local', path: p }));
      if (seq !== ticket) return;
      curPath = res.path || p;
      pathBar.textContent = curPath;
      manualInput.value = curPath;
      const items = [];
      if (res.parent && res.parent !== curPath) {
        items.push(button('↑ ' + res.parent, () => load(res.parent)));
      }
      if (res.missing) {
        items.push(el('div', { className: 'sb-empty-hint', text: 'Folder not found: ' + curPath }));
        if (res.suggestion) {
          const sug = button('▸ ' + res.suggestion, () => load(res.suggestion));
          sug.className = 'primary';
          items.push(sug);
        }
      } else {
        for (const d of (res.dirs || [])) {
          const next = (curPath === '/' ? '' : curPath.replace(/\/$/, '')) + '/' + d;
          items.push(button(d + '/', () => load(next)));
        }
        if (!items.length) {
          items.push(el('div', { className: 'sb-empty-hint', text: 'No subfolders' }));
        }
      }
      listEl.replaceChildren(...items);
    } catch (e) {
      if (seq !== ticket) return;
      errEl.textContent = e.message || 'Failed to read directory';
      errEl.hidden = false;
      listEl.replaceChildren();
    }
  }

  box.append(errEl, roots, pathBar, manualRow, listEl, el('div', { className: 'modal-actions' }, backBtn, pickBtn));
  pane('Select Folder on Server', [box], 'dir-picker', 'modal');
  load(curPath);
}

async function openFilePreviewModal(filePath, fileName) {
  try {
    const res = await apiReq('GET', 'files/preview?' + new URLSearchParams({ path: filePath }));
    const pre = el('pre', { className: 'file-preview-code', text: res.binary ? '(Binary file — use Download)' : (res.content || '(Empty file)') });
    const meta = el('div', { className: 'form-hint', text: `${res.path} · ${formatFileSize(res.size)}${res.truncated ? ' (showing first 256 KB)' : ''}` });
    const dl = el('a', {
      className: 'primary btn-link',
      href: new URL(apiPrefix() + 'files/download?' + new URLSearchParams({ path: filePath }), base).toString(),
      download: fileName || '',
      text: '↓ Download'
    });
    const closeBtn = button('Close', () => dialog.close());
    closeBtn.className = 'secondary';
    pane(fileName || 'File Preview', [meta, pre, el('div', { className: 'modal-actions' }, closeBtn, dl)], 'file-preview', 'modal');
  } catch (e) {
    notice(e.message || 'Failed to open file');
  }
}

function confirmDeleteFile(fullPath, entry) {
  const kind = entry.is_dir ? 'folder' : 'file';
  const desc = el('p', {
    className: 'form-hint',
    text: `Permanently delete ${kind} "${entry.name}" from ${filesPath}? This cannot be undone.`
  });
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const delBtn = button('Delete', async () => {
    delBtn.disabled = true;
    try {
      await apiReq('DELETE', 'files?' + new URLSearchParams({ path: fullPath }));
      dialog.close();
      notice('Deleted: ' + entry.name);
      await renderFilesView(filesPath);
    } catch (err) {
      delBtn.disabled = false;
      notice(err.message || 'Failed to delete ' + kind);
    }
  });
  delBtn.className = 'danger';
  const actions = el('div', { className: 'modal-actions' }, cancelBtn, delBtn);
  pane(`Delete ${entry.is_dir ? 'Folder' : 'File'}?`, [desc, actions], 'file-delete', 'modal');
}

async function uploadFilesToDir(dirPath, fileList) {
  if (!fileList || !fileList.length) return;
  for (const file of Array.from(fileList)) {
    notice('Uploading ' + file.name + '…');
    const url = new URL(apiPrefix() + 'files/upload?' + new URLSearchParams({ dir: dirPath, name: file.name }), base);
    const res = await fetch(url, { method: 'POST', body: file });
    if (!res.ok) {
      throw Error((await res.text()).trim() || 'Upload failed: ' + file.name);
    }
  }
  notice('Uploaded files: ' + fileList.length);
  await renderFilesView(dirPath);
}

async function renderFilesView(pathArg) {
  const root = $('files-view');
  if (!root) return;
  if (pathArg !== undefined) filesPath = pathArg;
  if (filesLoading) return;
  filesLoading = true;

  try {
    const q = new URLSearchParams({ path: filesPath });
    if (filesShowHidden) q.set('hidden', '1');
    const data = await apiReq('GET', 'files?' + q.toString());
    filesPath = data.path || filesPath;

    const wrap = el('div', { className: 'files-wrap' });

    const upBtn = button('↑ Up', () => renderFilesView(data.parent || '/'));
    upBtn.className = 'secondary';
    upBtn.disabled = !data.parent || data.parent === filesPath;

    const hiddenBtn = button(filesShowHidden ? '• Hidden: on' : '• Hidden: off', () => {
      filesShowHidden = !filesShowHidden;
      renderFilesView(filesPath);
    });
    hiddenBtn.className = 'secondary';

    const fileInput = el('input', { type: 'file', multiple: true, hidden: true });
    fileInput.onchange = () => {
      if (fileInput.files?.length) uploadFilesToDir(filesPath, fileInput.files).catch(e => notice(e.message));
    };
    const uploadBtn = button('↑ Upload', () => fileInput.click());
    uploadBtn.className = 'secondary';

    const launchBtn = button('▶ Launch Agent Here', () => {
      launchCatalog = catalog;
      launchWorker = '';
      teamLaunch = false;
      pickAgent('local', filesPath);
    });
    launchBtn.className = 'primary';

    const refreshBtn = button('↻', () => renderFilesView(filesPath));
    refreshBtn.className = 'secondary';
    refreshBtn.title = 'Refresh';
    refreshBtn.setAttribute('aria-label', 'Refresh files');

    const head = el('div', { className: 'files-header' },
      el('div', { className: 'files-title-group' },
        el('h1', { text: 'Files' + (activeServer ? ' · ' + activeServer : '') }),
        el('code', { className: 'files-path', text: filesPath })
      ),
      el('div', { className: 'access-header-actions' }, upBtn, hiddenBtn, uploadBtn, launchBtn, refreshBtn, fileInput)
    );
    wrap.append(head);

    // Drag-and-drop upload zone
    const dropZone = el('div', { className: 'files-drop-hint', text: 'Drag and drop files here to upload to ' + filesPath });
    wrap.ondragover = e => { e.preventDefault(); wrap.classList.add('is-dragover'); };
    wrap.ondragleave = () => wrap.classList.remove('is-dragover');
    wrap.ondrop = e => {
      e.preventDefault();
      wrap.classList.remove('is-dragover');
      if (e.dataTransfer?.files?.length) {
        uploadFilesToDir(filesPath, e.dataTransfer.files).catch(err => notice(err.message));
      }
    };
    wrap.append(dropZone);

    const table = el('div', { className: 'files-list' });
    const entries = data.entries || [];
    if (!entries.length) {
      table.append(el('div', { className: 'sb-empty-hint', text: 'Folder is empty' }));
    } else {
      for (const entry of entries) {
        const full = (filesPath === '/' ? '' : filesPath.replace(/\/$/, '')) + '/' + entry.name;
        const row = el('div', { className: 'file-row' });
        const mainBtn = button(entry.is_dir ? entry.name + '/' : entry.name, () => {
          if (entry.is_dir) return renderFilesView(full);
          return openFilePreviewModal(full, entry.name);
        });
        mainBtn.className = 'file-row-name' + (entry.is_dir ? ' is-dir' : '');
        const meta = el('span', { className: 'file-row-meta', text: (entry.is_dir ? 'dir' : formatFileSize(entry.size)) + ' · ' + (entry.mode || '') });
        const acts = el('div', { className: 'file-row-actions' });
        if (!entry.is_dir) {
          const dl = el('a', {
            className: 'wc-btn',
            href: new URL(apiPrefix() + 'files/download?' + new URLSearchParams({ path: full }), base).toString(),
            download: entry.name,
            'aria-label': 'Download ' + entry.name,
            text: '↓'
          });
          dl.title = 'Download';
          acts.append(dl);
        }
        const del = button('✕', () => confirmDeleteFile(full, entry));
        del.className = 'wc-btn danger';
        del.title = 'Delete';
        del.setAttribute('aria-label', 'Delete ' + entry.name);
        acts.append(del);
        row.append(mainBtn, meta, acts);
        table.append(row);
      }
    }
    wrap.append(table);
    root.replaceChildren(wrap);
  } catch (e) {
    root.replaceChildren(el('div', { className: 'access-empty' },
      el('h2', { text: 'File manager unavailable' }),
      el('p', { text: e.message || 'Update the srv binary on the server or select an HTTPS node.' })
    ));
  } finally {
    filesLoading = false;
  }
}
