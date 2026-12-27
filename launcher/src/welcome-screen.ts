import './welcome-screen.css'

/** Visual welcome screen. No credentials are collected by this preview. */
export function showWelcomeScreen(): void {
  if (document.getElementById('welcome-screen')) return
  const screen = document.createElement('section')
  screen.id = 'welcome-screen'
  screen.className = 'welcome-screen'
  screen.setAttribute('aria-label', 'Accueil JACK’DANIELS')
  screen.innerHTML = `
    <div class="welcome-layout">
      <div class="welcome-brand">
        <img src="/brand/bottle.svg" alt="">
        <p class="welcome-version">LAUNCHER 2.0</p>
        <h1>JACK'DANIELS</h1>
        <p>Ton espace de lancement, de réglages et de sauvegardes.</p>
        <div class="welcome-benefit"><span>▣</span><div><strong>Réglages graphiques</strong><small>Adapte les paramètres à ton PC.</small></div></div>
        <div class="welcome-benefit"><span>◇</span><div><strong>Composants d’exécution</strong><small>Retrouve les composants dans Système.</small></div></div>
      </div>
      <div class="welcome-card" role="region" aria-label="Connexion">
        <h2>Connexion</h2><p>Aperçu de l’écran de compte.</p>
        <div class="welcome-tabs" aria-label="Aperçu des onglets">
          <button type="button" class="selected" data-welcome-tab="login" aria-pressed="true">Connexion</button>
          <button type="button" data-welcome-tab="signup" aria-pressed="false">Créer un compte</button>
        </div>
        <div class="welcome-field">Pseudo<span>Ton pseudo</span></div>
        <div class="welcome-field">Mot de passe<span>Ton mot de passe</span></div>
        <div class="welcome-field" id="welcome-confirm" hidden>Confirmer le mot de passe<span>Retape ton mot de passe</span></div>
        <p class="welcome-note">Les comptes ne sont pas encore disponibles.</p>
        <button type="button" class="welcome-continue">Continuer sans compte</button>
      </div>
    </div>`
  screen.querySelectorAll<HTMLButtonElement>('[data-welcome-tab]').forEach(button => {
    button.addEventListener('click', () => {
      const signup = button.dataset.welcomeTab === 'signup'
      screen.querySelector('h2')!.textContent = signup ? 'Créer un compte' : 'Connexion'
      screen.querySelector<HTMLElement>('#welcome-confirm')!.hidden = !signup
      screen.querySelectorAll<HTMLButtonElement>('[data-welcome-tab]').forEach(tab => {
        tab.classList.toggle('selected', tab === button)
        tab.setAttribute('aria-pressed', String(tab === button))
      })
    })
  })
  screen.querySelector('.welcome-continue')!.addEventListener('click', () => screen.remove())
  document.body.append(screen)
}
