const $ = id => document.getElementById(id);
const dialog = $('profile-dialog');
let mode = 'create';
let pendingFiles = [];
let current = localStorage.getItem('jd-current-profile') || '';
const profiles = () => JSON.parse(localStorage.getItem('jd-profiles') || '[]');
function selectProfile(name) {
  current = name;
  localStorage.setItem('jd-current-profile', name);
  $('login').textContent = name || 'Connexion';
  $('save-status').textContent = name ? 'Profil local : ' + name : 'Stockage sur cet appareil';
  dialog.close();
  renderSaves();
  if (pendingFiles.length) {
    const files = pendingFiles;
    pendingFiles = [];
    storeFiles(files);
  }
}
function openProfile(next) {
  mode = next;
  $('dialog-title').textContent = next === 'create' ? 'Créer un profil local' : 'Connexion locale';
  $('name-label').hidden = next !== 'create';
  $('profile-name').hidden = next !== 'create';
  $('profile-name').value = '';
  $('profile-error').textContent = '';
  $('profile-submit').hidden = next !== 'create';
  const options = $('profile-options');
  options.replaceChildren();
  if (next === 'login') {
    const names = profiles();
    if (!names.length) options.append(Object.assign(document.createElement('p'), {textContent:'Aucun profil local sur ce navigateur.'}));
    names.forEach(name => {
      const b = document.createElement('button');
      b.type = 'button'; b.className = 'secondary'; b.textContent = name;
      b.onclick = () => selectProfile(name); options.append(b);
    });
    const create = document.createElement('button');
    create.type = 'button'; create.className = 'primary'; create.textContent = 'Créer un profil local';
    create.onclick = () => openProfile('create'); options.append(create);
    if (current) {
      const out = document.createElement('button');
      out.type = 'button'; out.className = 'secondary'; out.textContent = 'Fermer le profil';
      out.onclick = () => { selectProfile(''); pendingFiles = []; }; options.append(out);
    }
  }
  if (!dialog.open) dialog.showModal();
  if (next === 'create') $('profile-name').focus();
}
$('login').onclick = () => openProfile('login');
$('signup').onclick = $('hero-signup').onclick = () => openProfile('create');
document.querySelectorAll('[data-profile]').forEach(b => b.onclick = () => openProfile('create'));
$('close-dialog').onclick = () => { pendingFiles = []; dialog.close(); };
dialog.addEventListener('cancel', () => { pendingFiles = []; });
$('profile-form').onsubmit = event => {
  event.preventDefault();
  if (mode !== 'create') return;
  const name = $('profile-name').value.trim();
  if (!name || profiles().some(n => n.toLowerCase() === name.toLowerCase())) {
    $('profile-error').textContent = 'Choisis un pseudo unique sur ce navigateur.'; return;
  }
  localStorage.setItem('jd-profiles', JSON.stringify([...profiles(), name]));
  selectProfile(name);
};
const db = new Promise((resolve, reject) => {
  const request = indexedDB.open('jackdaniels-local-saves', 1);
  request.onupgradeneeded = () => request.result.createObjectStore('files', {keyPath:'id'});
  request.onsuccess = () => resolve(request.result);
  request.onerror = () => reject(request.error);
});
async function transaction(action, write = false) {
  const database = await db;
  return new Promise((resolve, reject) => {
    const tx = database.transaction('files', write ? 'readwrite' : 'readonly');
    const result = action(tx.objectStore('files'));
    tx.oncomplete = () => resolve(result.result);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}
function saveError(error) {
  $('save-status').textContent = 'Stockage indisponible : ' + (error?.message || 'vérifie ton navigateur');
}
async function storeFiles(files) {
  try {
    for (const file of files) {
      const id = typeof crypto.randomUUID === 'function' ? crypto.randomUUID() : Date.now() + '-' + Math.random();
      await transaction(store => store.put({id, profile:current, name:file.name, file, date:Date.now()}), true);
    }
    await renderSaves();
  } catch (error) { saveError(error); }
}
function downloadFile(file, name) {
  const url = URL.createObjectURL(file);
  const link = document.createElement('a');
  link.href = url; link.download = name; link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
async function renderSaves() {
  const list = $('save-list');
  list.replaceChildren();
  try {
    const files = (await transaction(store => store.getAll())).filter(f => f.profile === current).sort((a,b) => b.date-a.date);
    if (!files.length) {
      list.append(Object.assign(document.createElement('p'), {className:'empty',textContent:'Aucun fichier ajouté pour le moment.'}));
      return;
    }
    files.forEach(file => {
      const row = document.createElement('div'); row.className = 'save-item';
      const name = document.createElement('span'); name.textContent = file.name;
      const get = document.createElement('button'); get.textContent = '↓'; get.title = 'Télécharger';
      get.onclick = () => downloadFile(file.file, file.name);
      const remove = document.createElement('button'); remove.textContent = '×'; remove.title = 'Supprimer';
      remove.onclick = async () => {
        if (!confirm('Supprimer cette copie locale ?')) return;
        try { await transaction(store => store.delete(file.id), true); await renderSaves(); }
        catch (error) { saveError(error); }
      };
      row.append(name, get, remove); list.append(row);
    });
  } catch (error) { saveError(error); }
}
$('add-save').onclick = () => $('save-file').click();
$('save-file').onchange = () => {
  const files = [...$('save-file').files];
  $('save-file').value = '';
  if (!files.length) return;
  if (!current) { pendingFiles = files; openProfile('create'); }
  else storeFiles(files);
};
const links = [...document.querySelectorAll('.nav-links a')];
function updateNavigation() {
  const y = window.scrollY + 135;
  let active = links[0];
  links.forEach(link => {
    const target = document.querySelector(link.getAttribute('href'));
    if (target && target.getBoundingClientRect().top + window.scrollY <= y) active = link;
  });
  links.forEach(link => link.classList.toggle('active', link === active));
  $('back-top').classList.toggle('visible', window.scrollY > 500);
}
$('menu-toggle').onclick = () => {
  const open = $('nav-links').classList.toggle('open');
  $('menu-toggle').setAttribute('aria-expanded', String(open));
};
links.forEach(link => link.addEventListener('click', () => {
  $('nav-links').classList.remove('open');
  $('menu-toggle').setAttribute('aria-expanded','false');
}));
$('back-top').onclick = () => window.scrollTo({top:0,behavior:'smooth'});
window.addEventListener('scroll', updateNavigation, {passive:true});
if (current && profiles().includes(current)) {
  $('login').textContent = current;
  $('save-status').textContent = 'Profil local : ' + current;
} else current = '';
renderSaves();
updateNavigation();
