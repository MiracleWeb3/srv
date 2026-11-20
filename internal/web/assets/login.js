const form = document.querySelector('form');
async function login(credentials) {
  const message = document.querySelector('#message');
  const button = form.querySelector('button');
  button.disabled = true;
  try {
    const response = await fetch('login', {
      method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(credentials)
    });
    if (response.ok) { location.replace(response.headers.get("Location") || location.pathname); return; }
    message.textContent = credentials.pair && response.status === 401
      ? 'Ссылка использована или истекла. Введите ключ доступа.' : await response.text();
  } catch { message.textContent = 'Нет связи с сервером'; }
  finally { button.disabled = false; }
}
form.onsubmit = e => { e.preventDefault(); login({key:document.querySelector('#key').value}); };
const token = new URLSearchParams(location.hash.slice(1)).get('pair');
if (token) {
  history.replaceState(null, '', location.pathname);
  login({pair:token});
}
