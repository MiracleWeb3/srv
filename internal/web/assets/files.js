'use strict';

// Visual Directory Picker (reused by Access Control) & MobaXterm-style File Manager.
// Strictly uses DOM node creation + textContent for XSS safety.

let filesPath = '~';
let filesShowHidden = false;
let filesLoading = false;

function formatFileSize(bytes) {
  if (bytes == null || bytes < 0) return '';
  if (bytes < 1024) return bytes + ' Б';
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + ' КБ';
  if (bytes < 1024 * 1024 * 1024) return (bytes / (1024 * 1024)).toFixed(1) + ' МБ';
  return (bytes / (1024 * 1024 * 1024)).toFixed(2) + ' ГБ';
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
    'aria-label': 'Перейти по пути'
  });
  manualInput.onkeydown = e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      if (manualInput.value.trim()) load(manualInput.value.trim());
    }
  };
  const goBtn = button('Перейти', () => { if (manualInput.value.trim()) load(manualInput.value.trim()); });
  const manualRow = el('div', { className: 'dir-add-row' }, manualInput, goBtn);

  const pickBtn = button('✓ Выбрать эту папку', () => {
    if (onPick) onPick(curPath);
  });
  pickBtn.className = 'primary';

  const backBtn = button('Отмена', () => {
    if (onCancel) onCancel();
    else dialog.close();
  });
  backBtn.className = 'secondary';

  async function load(p) {
    const seq = ++ticket;
    errEl.hidden = true;
    listEl.replaceChildren(el('div', { className: 'sb-empty-hint', text: 'Загрузка…' }));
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
        items.push(el('div', { className: 'sb-empty-hint', text: 'Папка не найдена: ' + curPath }));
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
          items.push(el('div', { className: 'sb-empty-hint', text: 'Подпапок нет' }));
        }
      }
      listEl.replaceChildren(...items);
    } catch (e) {
      if (seq !== ticket) return;
      errEl.textContent = e.message || 'Не удалось прочитать каталог';
      errEl.hidden = false;
      listEl.replaceChildren();
    }
  }

  box.append(errEl, roots, pathBar, manualRow, listEl, el('div', { className: 'modal-actions' }, backBtn, pickBtn));
  pane('Выбрать папку на сервере', [box], 'dir-picker', 'modal');
  load(curPath);
}

async function openFilePreviewModal(filePath, fileName) {
  try {
    const res = await apiReq('GET', 'files/preview?' + new URLSearchParams({ path: filePath }));
    const pre = el('pre', { className: 'file-preview-code', text: res.binary ? '(Бинарный файл — используйте скачивание)' : (res.content || '(Пустой файл)') });
    const meta = el('div', { className: 'form-hint', text: `${res.path} · ${formatFileSize(res.size)}${res.truncated ? ' (показаны первые 256 КБ)' : ''}` });
    const dl = el('a', {
      className: 'primary btn-link',
      href: new URL(apiPrefix() + 'files/download?' + new URLSearchParams({ path: filePath }), base).toString(),
      download: fileName || '',
      text: '↓ Скачать'
    });
    const closeBtn = button('Закрыть', () => dialog.close());
    closeBtn.className = 'secondary';
    pane(fileName || 'Просмотр файла', [meta, pre, el('div', { className: 'modal-actions' }, closeBtn, dl)], 'file-preview', 'modal');
  } catch (e) {
    notice(e.message || 'Не удалось открыть файл');
  }
}

async function uploadFilesToDir(dirPath, fileList) {
  if (!fileList || !fileList.length) return;
  for (const file of Array.from(fileList)) {
    notice('Загрузка ' + file.name + '…');
    const url = new URL(apiPrefix() + 'files/upload?' + new URLSearchParams({ dir: dirPath, name: file.name }), base);
    const res = await fetch(url, { method: 'POST', body: file });
    if (!res.ok) {
      throw Error((await res.text()).trim() || 'Ошибка загрузки ' + file.name);
    }
  }
  notice('✓ Загружено файлов: ' + fileList.length);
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

    const upBtn = button('↑ Вверх', () => renderFilesView(data.parent || '/'));
    upBtn.className = 'secondary';
    upBtn.disabled = !data.parent || data.parent === filesPath;

    const hiddenBtn = button(filesShowHidden ? '• Скрытые: вкл' : '• Скрытые: выкл', () => {
      filesShowHidden = !filesShowHidden;
      renderFilesView(filesPath);
    });
    hiddenBtn.className = 'secondary';

    const fileInput = el('input', { type: 'file', multiple: true, hidden: true });
    fileInput.onchange = () => {
      if (fileInput.files?.length) uploadFilesToDir(filesPath, fileInput.files).catch(e => notice(e.message));
    };
    const uploadBtn = button('↑ Загрузить', () => fileInput.click());
    uploadBtn.className = 'secondary';

    const launchBtn = button('▶ Агент здесь', () => {
      launchCatalog = catalog;
      launchWorker = '';
      teamLaunch = false;
      pickAgent('local', filesPath);
    });
    launchBtn.className = 'primary';

    const refreshBtn = button('↻', () => renderFilesView(filesPath));
    refreshBtn.className = 'secondary';
    refreshBtn.title = 'Обновить';

    const head = el('div', { className: 'files-header' },
      el('div', { className: 'files-title-group' },
        el('h1', { text: 'Файлы' + (activeServer ? ' · ' + activeServer : '') }),
        el('code', { className: 'files-path', text: filesPath })
      ),
      el('div', { className: 'access-header-actions' }, upBtn, hiddenBtn, uploadBtn, launchBtn, refreshBtn, fileInput)
    );
    wrap.append(head);

    // Drag-and-drop upload zone
    const dropZone = el('div', { className: 'files-drop-hint', text: 'Перетащите файлы сюда для загрузки в ' + filesPath });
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
      table.append(el('div', { className: 'sb-empty-hint', text: 'Папка пуста' }));
    } else {
      for (const entry of entries) {
        const full = (filesPath === '/' ? '' : filesPath.replace(/\/$/, '')) + '/' + entry.name;
        const row = el('div', { className: 'file-row' });
        const mainBtn = button(entry.is_dir ? entry.name + '/' : entry.name, () => {
          if (entry.is_dir) return renderFilesView(full);
          return openFilePreviewModal(full, entry.name);
        });
        mainBtn.className = 'file-row-name' + (entry.is_dir ? ' is-dir' : '');
        const meta = el('span', { className: 'file-row-meta', text: (entry.is_dir ? 'папка' : formatFileSize(entry.size)) + ' · ' + (entry.mode || '') });
        const acts = el('div', { className: 'file-row-actions' });
        if (!entry.is_dir) {
          const dl = el('a', {
            className: 'wc-btn',
            href: new URL(apiPrefix() + 'files/download?' + new URLSearchParams({ path: full }), base).toString(),
            download: entry.name,
            text: '↓'
          });
          dl.title = 'Скачать';
          acts.append(dl);
        }
        const del = button('✕', async () => {
          if (!confirm('Удалить ' + entry.name + '?')) return;
          await apiReq('DELETE', 'files?' + new URLSearchParams({ path: full }));
          notice('Удалено: ' + entry.name);
          await renderFilesView(filesPath);
        });
        del.className = 'wc-btn danger';
        del.title = 'Удалить';
        acts.append(del);
        row.append(mainBtn, meta, acts);
        table.append(row);
      }
    }
    wrap.append(table);
    root.replaceChildren(wrap);
  } catch (e) {
    root.replaceChildren(el('div', { className: 'access-empty' },
      el('h2', { text: 'Файловый менеджер недоступен' }),
      el('p', { text: e.message || 'Обновите бинарник srv на сервере или выберите HTTPS-узел.' })
    ));
  } finally {
    filesLoading = false;
  }
}
