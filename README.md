# StreamBoard Desktop

Soundboard autonome, sans Stream Deck : n'importe quelle touche, combinaison,
bouton ou molette de souris déclenche des sons. Un **clic long** ouvre une
**barre de sélection** par-dessus le jeu ; un **clic simple** joue le son
sélectionné.

Projet de BKNadir (CMDR MDLuffy). Soutien : https://ko-fi.com/bknadir

## État : étape 1

| Fonction | État |
| --- | --- |
| Raccourcis clavier / souris / molette, gestes simple, double, triple, long | ✅ |
| Barre de sélection horizontale (flottante, collée en haut, collée en bas) | ✅ |
| Recherche par code (chiffres), Échap pour annuler, effacer pour refermer | ✅ |
| Sons locaux et par lien (cache dans le dossier temporaire, retéléchargement auto) | ✅ |
| Ordre des sons par glisser-déposer, raccourci propre à un son | ✅ |
| Tirages (son au hasard dans une liste) | ✅ |
| Sortie principale + sortie d'écoute, volumes | ✅ |
| Lancer au démarrage, démarrer en arrière-plan, zone de notification | ✅ |
| Import / export de la config (`.streamboard`) | ✅ |
| 6 langues : fr, en, es, it, de, nl | ✅ |
| Mélange micro + sons, onglet Enregistrement | étape 2 |
| macOS | plus tard |

## Lancer en développement (Windows)

Prérequis : [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 20+, WebView2
(déjà présent sur Windows 10/11), « Desktop development with C++ » de Visual Studio Build Tools.

```powershell
npm install
npm run tauri dev
```

Construire l'installateur :

```powershell
npm run tauri build
```

Tests du moteur (gestes, barre, tirages, config) :

```powershell
cd src-tauri
cargo test
```

## Publier une version

Les builds GitHub se font **uniquement sur un tag** de version :

```powershell
git tag -a v0.2.0 -m "StreamBoard Desktop 0.2.0"        # release
git tag -a v0.2.0-pre.1 -m "StreamBoard Desktop 0.2.0"  # prerelease
git push origin <tag>
```

Le workflow `Release` compile l'installateur Windows et crée la release GitHub
(prerelease si le tag contient un « - »). La version du tag doit être celle de
`src-tauri/tauri.conf.json`.

## Organisation

```
src-tauri/src/
  config.rs       modèle de configuration (JSON)
  gesture.rs      moteur de gestes (simple, double, triple, long, molette)
  engine.rs       moteur : entrées → gestes → barre / actions
  input/          hooks clavier/souris bas niveau (Windows)
  audio.rs        lecture (rodio), sortie principale + écoute
  cache.rs        téléchargement et cache des sons par lien
  overlay.rs      fenêtre de la barre (placement, sans voler le focus)
  lib.rs          commandes Tauri, zone de notification, démarrage
src/
  main.ts         fenêtre de réglages (5 onglets)
  overlay.ts      barre de sélection
  locales/        traductions
```

## À savoir

- La barre ne s'affiche pas par-dessus un jeu en **plein écran exclusif** :
  utiliser le mode **fenêtré sans bordure**.
- Pour envoyer les sons dans Discord, choisir une **sortie virtuelle**
  (ex. VB-Cable) comme sortie principale.
- La config est dans `%APPDATA%\com.bknadir.streamboard\config.json`.
