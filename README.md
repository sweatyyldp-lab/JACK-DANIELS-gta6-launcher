# JACK'DANIELS Launcher

Sources du launcher Windows et du site statique.

## Organisation

- `launcher/` interface TypeScript et application Tauri/Rust.
- `launcher/bundled/` cœur et ressources intégrés à la compilation.
- `apps/`, `crates/`, `shaders/`, `third-party/` sources et ressources du moteur.
- `site/` site statique prêt à déployer sur Netlify, avec le téléchargement Windows.
- `Cargo.toml` et `Cargo.lock` configuration du workspace Rust.

## Compiler le launcher

Sous Windows, installer Rust avec la chaîne MSVC, les outils de compilation C++ Windows, Node.js et pnpm. Depuis la racine du dépôt, ouvrir PowerShell puis :

```powershell
Set-Location launcher
pnpm install --frozen-lockfile
pnpm tauri build --no-bundle
```

Le binaire est produit dans `launcher/src-tauri/target/release/`. La compilation du cœur inclus nécessite les ressources de `launcher/bundled/`.

## Site

Déployer le contenu de `site/` comme site statique. Le site et le launcher fournis ne disposent pas de comptes en ligne partagés. Les profils du site restent dans le navigateur.

Voir `LICENSE` et les licences des dépendances dans `third-party/`.
