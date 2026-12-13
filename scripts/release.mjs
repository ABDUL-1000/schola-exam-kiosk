// Builds a signed kiosk installer and the update file kiosks check:
//   release/schola-exam-kiosk-setup-<version>.exe
//   release/kiosk-latest.json
// Upload both to schola.com.ng/installers/. Installed kiosks offer the update on their
// start screen. The signing key stays on the build PC (never in git):
//   KIOSK_SIGNING_KEY=<path>  (default: ~/.tauri/schola-kiosk-updater.key)
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'

const keyPath = process.env.KIOSK_SIGNING_KEY || join(homedir(), '.tauri', 'schola-kiosk-updater.key')
if (!existsSync(keyPath)) {
  console.error(`No signing key at ${keyPath}. Without it kiosks can't trust the update.`)
  process.exit(1)
}

const { version, productName } = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'))
const cargo = readFileSync('src-tauri/Cargo.toml', 'utf8').match(/^version = "([^"]+)"/m)?.[1]
const pkg = JSON.parse(readFileSync('package.json', 'utf8')).version
if (cargo !== version || pkg !== version) {
  console.error(`Versions differ: tauri.conf.json ${version}, Cargo.toml ${cargo}, package.json ${pkg}. Make them the same.`)
  process.exit(1)
}

const r = spawnSync('npx tauri build', {
  stdio: 'inherit',
  shell: true,
  env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: readFileSync(keyPath, 'utf8').trim(), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? '' },
})
if (r.status !== 0) process.exit(r.status ?? 1)

const built = join('src-tauri', 'target', 'release', 'bundle', 'nsis', `${productName}_${version}_x64-setup.exe`)
const file = `schola-exam-kiosk-setup-${version}.exe`
mkdirSync('release', { recursive: true })
copyFileSync(built, join('release', file))
const latest = {
  version,
  notes: `Schola Exam Kiosk ${version}`,
  pub_date: new Date().toISOString(),
  platforms: {
    'windows-x86_64': { signature: readFileSync(`${built}.sig`, 'utf8').trim(), url: `https://schola.com.ng/installers/${file}` },
  },
}
writeFileSync(join('release', 'kiosk-latest.json'), JSON.stringify(latest, null, 2) + '\n')
console.log(`\nReady in release/: ${file} and kiosk-latest.json. Upload both to the website's installers folder.`)
