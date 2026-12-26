'use strict';

// Visual Directory Picker (reused by Access Control) & File Manager.
// Strictly uses DOM node creation + textContent for XSS safety.

let filesPath = '~';
let filesShowHidden = false;
let filesReqSeq = 0;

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

  const pickBtn = button('Select This Folder', () => {
    if (onPick) onPick(curPath);
  });
  pickBtn.className = 'primary';

  const backBtn = button('Cancel', () => {
    if (onCancel) onCancel();
    else if (typeof popSheet === 'function') popSheet();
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

function joinFilePath(dir, name) {
  return (dir === '/' ? '' : dir.replace(/\/$/, '')) + '/' + name;
}

function isPreviewableImageName(name) {
  return /\.(png|jpe?g|webp|gif|svg|bmp|ico|avif)$/i.test(String(name || ''));
}

async function openFilePreviewModal(filePath, fileName, startEditing = false) {
  try {
    const isImage = !startEditing && isPreviewableImageName(fileName || filePath);
    const dlUrl = new URL(apiPrefix() + 'files/download?' + new URLSearchParams({ path: filePath }), base).toString();
    const dl = el('a', {
      className: 'secondary btn-link',
      href: dlUrl,
      download: fileName || '',
      text: '↓ Download'
    });
    const closeBtn = button('Close', () => dialog.close());
    closeBtn.className = 'secondary';

    if (isImage) {
      const meta = el('div', { className: 'form-hint', text: `${filePath} · Quick Look Image Preview` });
      const img = el('img', { className: 'ql-image', src: dlUrl, alt: fileName || 'Image preview' });
      const stage = el('div', { className: 'ql-image-stage' }, img);
      img.onload = () => {
        if (img.naturalWidth && img.naturalHeight) {
          meta.textContent = `${filePath} · ${img.naturalWidth} × ${img.naturalHeight} px`;
        }
      };
      img.onerror = () => {
        stage.replaceChildren(el('div', { className: 'form-hint', text: 'Could not render image preview — use Download.' }));
      };
      const actions = el('div', { className: 'modal-actions' }, closeBtn, dl);
      pane(fileName || 'Quick Look', [meta, stage, actions], 'file-preview', 'modal');
      return;
    }

    const res = await apiReq('GET', 'files/preview?' + new URLSearchParams({ path: filePath }));
    const lineCount = res.binary ? 0 : String(res.content || '').split('\n').length;
    const meta = el('div', {
      className: 'form-hint',
      text: `${res.path} · ${res.binary ? 'Binary · ' : lineCount + ' lines · '}${formatFileSize(res.size)}${res.truncated ? ' (first 256 KB)' : ''}`
    });
    const pre = el('pre', { className: 'file-preview-code', text: res.binary ? '(Binary file — use Download)' : (res.content || '(Empty file)') });
    const editor = el('textarea', {
      className: 'file-editor-area',
      rows: 14,
      spellcheck: 'false',
      autocapitalize: 'off',
      autocorrect: 'off',
      'aria-label': 'File content'
    });
    editor.value = res.content || '';
    editor.hidden = true;

    const actions = el('div', { className: 'modal-actions' }, closeBtn, dl);
    if (!res.binary && !res.truncated) {
      let editing = false;
      const saveBtn = button('Save', async () => {
        saveBtn.disabled = true;
        try {
          await apiReq('POST', 'files/write?' + new URLSearchParams({ path: filePath }), { content: editor.value });
          pre.textContent = editor.value || '(Empty file)';
          notice('Saved: ' + (fileName || filePath));
          dialog.close();
          await renderFilesView(filesPath);
        } catch (err) {
          saveBtn.disabled = false;
          notice(err.message || 'Failed to save file');
        }
      });
      saveBtn.className = 'primary';
      saveBtn.hidden = true;

      const editBtn = button('Edit', () => {
        editing = !editing;
        pre.hidden = editing;
        editor.hidden = !editing;
        saveBtn.hidden = !editing;
        editBtn.textContent = editing ? 'Preview' : 'Edit';
        if (editing) requestAnimationFrame(() => editor.focus());
      });
      editBtn.className = 'secondary';
      actions.append(editBtn, saveBtn);
      if (startEditing) {
        editing = true;
        pre.hidden = true;
        editor.hidden = false;
        saveBtn.hidden = false;
        editBtn.textContent = 'Preview';
      }
    }
    pane(fileName || 'File Preview', [meta, pre, editor, actions], 'file-preview', 'modal');
    if (!editor.hidden) requestAnimationFrame(() => editor.focus());
  } catch (e) {
    notice(e.message || 'Failed to open file');
  }
}

function promptCreateFile(isDir) {
  const input = el('input', {
    type: 'text',
    placeholder: isDir ? 'new-folder' : 'notes.txt',
    autocomplete: 'off',
    autocapitalize: 'off',
    autocorrect: 'off',
    spellcheck: 'false',
    'aria-label': isDir ? 'Folder name' : 'File name'
  });
  const form = el('form', { className: 'modal-form' });
  const hint = el('p', { className: 'form-hint', text: `Create in ${filesPath}` });
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const createBtn = el('button', { type: 'submit', className: 'primary', text: isDir ? 'Create Folder' : 'Create File' });
  form.append(hint, input, el('div', { className: 'modal-actions' }, cancelBtn, createBtn));
  form.onsubmit = async e => {
    e.preventDefault();
    const name = input.value.trim();
    if (!name || name === '.' || name === '..' || /[\\/]/.test(name)) {
      notice('Enter a valid name without slashes');
      return;
    }
    createBtn.disabled = true;
    const full = joinFilePath(filesPath, name);
    try {
      if (isDir) {
        await apiReq('POST', 'files/mkdir', { path: full });
        dialog.close();
        notice('Created folder: ' + name);
        await renderFilesView(filesPath);
      } else {
        await apiReq('POST', 'files/write?' + new URLSearchParams({ path: full }), { content: '' });
        dialog.close();
        notice('Created file: ' + name);
        await renderFilesView(filesPath);
        await openFilePreviewModal(full, name, true);
      }
    } catch (err) {
      createBtn.disabled = false;
      notice(err.message || 'Failed to create');
    }
  };
  pane(isDir ? 'New Folder' : 'New File', [form], 'file-create', 'modal');
  requestAnimationFrame(() => input.focus());
}

function promptRenameFile(fullPath, entry) {
  const input = el('input', {
    type: 'text',
    autocomplete: 'off',
    autocapitalize: 'off',
    autocorrect: 'off',
    spellcheck: 'false',
    'aria-label': 'New name'
  });
  input.value = entry.name;
  const form = el('form', { className: 'modal-form' });
  const hint = el('p', { className: 'form-hint', text: `Rename in ${filesPath}` });
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const saveBtn = el('button', { type: 'submit', className: 'primary', text: 'Rename' });
  form.append(hint, input, el('div', { className: 'modal-actions' }, cancelBtn, saveBtn));
  form.onsubmit = async e => {
    e.preventDefault();
    const name = input.value.trim();
    if (!name || name === '.' || name === '..' || /[\\/]/.test(name)) {
      notice('Enter a valid name without slashes');
      return;
    }
    if (name === entry.name) {
      dialog.close();
      return;
    }
    saveBtn.disabled = true;
    try {
      await apiReq('POST', 'files/rename', { from: fullPath, to: joinFilePath(filesPath, name) });
      dialog.close();
      notice('Renamed to: ' + name);
      await renderFilesView(filesPath);
    } catch (err) {
      saveBtn.disabled = false;
      notice(err.message || 'Failed to rename');
    }
  };
  pane('Rename ' + (entry.is_dir ? 'Folder' : 'File'), [form], 'file-rename', 'modal');
  requestAnimationFrame(() => { input.focus(); input.select(); });
}

function confirmDeleteFile(fullPath, entry) {
  const kind = entry.is_dir ? 'folder' : 'file';
  const desc = el('p', {
    className: 'form-hint',
    text: entry.is_dir
      ? `Permanently delete folder "${entry.name}" and all of its contents from ${filesPath}? This cannot be undone.`
      : `Permanently delete file "${entry.name}" from ${filesPath}? This cannot be undone.`
  });
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const delBtn = button('Delete', async () => {
    delBtn.disabled = true;
    try {
      const params = new URLSearchParams({ path: fullPath });
      if (entry.is_dir) params.set('recursive', '1');
      await apiReq('DELETE', 'files?' + params.toString());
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
      throw parseApiError(res.status, await res.text(), 'Upload failed: ' + file.name);
    }
  }
  notice('Uploaded files: ' + fileList.length);
  await renderFilesView(dirPath);
}

function fileEntryIconName(entry) {
  if (entry.is_dir) return 'folder';
  const name = (entry.name || '').toLowerCase();
  const ext = name.includes('.') ? name.split('.').pop() : '';
  if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'ico', 'avif'].includes(ext)) return 'image';
  if (['js', 'ts', 'tsx', 'jsx', 'go', 'rs', 'py', 'rb', 'sh', 'bash', 'zsh', 'c', 'h', 'cpp', 'css', 'html', 'sql'].includes(ext)) return 'code';
  if (['json', 'yaml', 'yml', 'toml', 'ini', 'env', 'conf', 'cfg', 'lock'].includes(ext) || name === 'caddyfile' || name === 'dockerfile' || name === 'makefile' || name.startsWith('.')) return 'config';
  if (['md', 'txt', 'log', 'csv', 'rst'].includes(ext)) return 'doc';
  return 'file';
}

function buildFilesBreadcrumbs(pathStr) {
  const nav = el('nav', { className: 'files-crumbs', 'aria-label': 'Current folder path' });
  const parts = pathStr === '/' ? [] : pathStr.split('/').filter(Boolean);
  const rootBtn = button('/', () => renderFilesView('/'));
  rootBtn.className = 'crumb-btn' + (parts.length === 0 ? ' is-current' : '');
  nav.append(rootBtn);
  let acc = '';
  parts.forEach((seg, idx) => {
    acc += '/' + seg;
    const targetPath = acc;
    if (idx > 0) nav.append(el('span', { className: 'crumb-sep', text: '/' }));
    const isLast = idx === parts.length - 1;
    const b = button(seg, () => renderFilesView(targetPath));
    b.className = 'crumb-btn' + (isLast ? ' is-current' : '');
    if (isLast) b.setAttribute('aria-current', 'page');
    nav.append(b);
  });
  return nav;
}

async function renderFilesView(pathArg) {
  const root = $('files-view');
  if (!root) return;
  const sameDir = pathArg === undefined || pathArg === filesPath;
  const keepScroll = sameDir ? root.scrollTop : 0;
  if (pathArg !== undefined) filesPath = pathArg;
  const seq = ++filesReqSeq;

  try {
    const q = new URLSearchParams({ path: filesPath });
    if (filesShowHidden) q.set('hidden', '1');
    const data = await apiReq('GET', 'files?' + q.toString());
    if (seq !== filesReqSeq) return;
    filesPath = data.path || filesPath;

    const wrap = el('div', { className: 'files-wrap' });

    const upBtn = button('', () => renderFilesView(data.parent || '/'));
    upBtn.className = 'files-tool-btn files-tool-icon';
    upBtn.disabled = !data.parent || data.parent === filesPath;
    upBtn.title = 'Parent folder';
    upBtn.setAttribute('aria-label', 'Parent folder');
    upBtn.append(ico('up'));

    const refreshBtn = button('', () => renderFilesView(filesPath));
    refreshBtn.className = 'files-tool-btn files-tool-icon';
    refreshBtn.title = 'Refresh';
    refreshBtn.setAttribute('aria-label', 'Refresh files');
    refreshBtn.append(ico('refresh'));

    const launchBtn = button('', () => newSession(false, filesPath));
    launchBtn.className = 'primary files-launch-btn';
    launchBtn.append(ico('terminal'), el('span', { text: 'New Chat Here' }));

    const newFileBtn = button('', () => promptCreateFile(false));
    newFileBtn.className = 'files-tool-btn';
    newFileBtn.append(ico('filePlus'), el('span', { text: 'File' }));

    const newFolderBtn = button('', () => promptCreateFile(true));
    newFolderBtn.className = 'files-tool-btn';
    newFolderBtn.append(ico('folderPlus'), el('span', { text: 'Folder' }));

    const fileInput = el('input', { type: 'file', multiple: true, hidden: true });
    fileInput.onchange = () => {
      if (fileInput.files?.length) uploadFilesToDir(filesPath, fileInput.files).catch(e => notice(e.message));
    };
    const uploadBtn = button('', () => fileInput.click());
    uploadBtn.className = 'files-tool-btn';
    uploadBtn.append(ico('upload'), el('span', { text: 'Upload' }));

    const hiddenBtn = button('', () => {
      filesShowHidden = !filesShowHidden;
      renderFilesView(filesPath);
    });
    hiddenBtn.className = 'files-tool-btn';
    hiddenBtn.setAttribute('aria-pressed', String(filesShowHidden));
    hiddenBtn.title = filesShowHidden ? 'Showing hidden files' : 'Show hidden files';
    hiddenBtn.append(ico('eye'), el('span', { text: 'Hidden' }));

    const titleRow = el('div', { className: 'files-title-row' },
      el('h1', { text: 'Files' + (activeServer ? ' · ' + activeServer : '') }),
      launchBtn
    );

    const pathStrip = el('div', { className: 'files-path-strip' },
      upBtn,
      buildFilesBreadcrumbs(filesPath),
      refreshBtn
    );

    const toolsRow = el('div', { className: 'files-tools' },
      newFileBtn, newFolderBtn, uploadBtn, hiddenBtn, fileInput
    );

    const head = el('div', { className: 'files-header' }, titleRow, pathStrip, toolsRow);
    wrap.append(head);

    // Drag-and-drop upload zone
    const dropZone = el('div', { className: 'files-drop-hint', text: 'Drop files anywhere here to upload to ' + filesPath });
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
      table.append(el('div', { className: 'sb-empty-hint files-empty', text: 'Folder is empty' }));
    } else {
      for (const entry of entries) {
        const full = joinFilePath(filesPath, entry.name);
        const kind = fileEntryIconName(entry);
        const wrapRow = el('div', { className: 'swipe-row-wrap file-row' + (entry.is_dir ? ' is-dir' : '') });

        // Apple iOS swipe-left tray (revealed via 1:1 touch drag)
        const tray = el('div', { className: 'swipe-tray' });
        const swRen = button('Rename', () => promptRenameFile(full, entry));
        swRen.className = 'swipe-act is-blue';
        const swDel = button('Delete', () => confirmDeleteFile(full, entry));
        swDel.className = 'swipe-act is-red';
        tray.append(swRen, swDel);

        // Clean Apple Files row surface (zero cluttered inline boxes)
        const surface = el('div', { className: 'swipe-row-surface file-row-surface' });
        const mainBtn = button('', () => {
          if (entry.is_dir) return renderFilesView(full);
          return openFilePreviewModal(full, entry.name);
        });
        mainBtn.className = 'file-row-main';
        if (!entry.is_dir) {
          mainBtn.dataset.qlPath = full;
          mainBtn.dataset.qlName = entry.name;
          mainBtn.onkeydown = e => {
            if (e.key === ' ' && !e.ctrlKey && !e.metaKey && !e.altKey) {
              e.preventDefault();
              openFilePreviewModal(full, entry.name);
            }
          };
        }
        const iconWrap = el('span', { className: 'file-row-ico is-' + kind }, ico(kind));
        const textWrap = el('span', { className: 'file-row-text' },
          el('span', { className: 'file-row-name' + (entry.is_dir ? ' is-dir' : ''), text: entry.name }),
          el('span', { className: 'file-row-meta', text: entry.is_dir ? 'Folder' : formatFileSize(entry.size) })
        );
        mainBtn.append(iconWrap, textWrap);

        // Trailing accessory: quiet borderless '...' action sheet + disclosure chevron on folders
        const moreBtn = button('', e => {
          e?.stopPropagation?.();
          const acts = [];
          if (!entry.is_dir) {
            acts.push(makeSheetRow('eye', 'Open & Edit', () => { dialog.close(); openFilePreviewModal(full, entry.name); }));
            const dlRow = makeSheetRow('download', 'Download', () => {
              const a = document.createElement('a');
              a.href = new URL(apiPrefix() + 'files/download?' + new URLSearchParams({ path: full }), base).toString();
              a.download = entry.name;
              a.click();
              dialog.close();
            }, { chevron: false });
            acts.push(dlRow);
          } else {
            acts.push(makeSheetRow('terminal', 'New Chat in Folder', () => { dialog.close(); newSession(false, full); }));
          }
          acts.push(makeSheetRow('edit', 'Rename', () => promptRenameFile(full, entry)));
          const groups = [
            makeSheetGroup('', acts),
            makeSheetGroup('', [makeSheetRow('trash', 'Delete ' + (entry.is_dir ? 'Folder' : 'File'), () => confirmDeleteFile(full, entry), { danger: true, chevron: false })])
          ];
          pane(entry.name, groups, 'file-actions');
        });
        moreBtn.className = 'file-row-more';
        moreBtn.setAttribute('aria-label', 'Actions for ' + entry.name);
        moreBtn.title = 'More actions';
        const dots = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        dots.setAttribute('viewBox', '0 0 24 24');
        dots.setAttribute('aria-hidden', 'true');
        for (const cx of [5, 12, 19]) {
          const c = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
          c.setAttribute('cx', String(cx));
          c.setAttribute('cy', '12');
          c.setAttribute('r', '1.6');
          dots.append(c);
        }
        moreBtn.append(dots);

        surface.append(mainBtn, moreBtn);
        if (entry.is_dir) {
          const chev = el('span', { className: 'file-row-chev' }, ico('chevron'));
          surface.append(chev);
        }
        wrapRow.append(tray, surface);
        if (window.Fluid?.attachSwipeRow) window.Fluid.attachSwipeRow(wrapRow, surface, 148);
        table.append(wrapRow);
      }
    }
    wrap.append(table);
    root.replaceChildren(wrap);
    root.scrollTop = keepScroll;
  } catch (e) {
    if (seq !== filesReqSeq) return;
    root.replaceChildren(el('div', { className: 'access-empty' },
      el('h2', { text: 'File manager unavailable' }),
      el('p', { text: e.message || 'Update the srv binary on the server or select an HTTPS node.' })
    ));
  }
}
