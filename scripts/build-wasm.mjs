// Builds the editing rules (wasm/ → intertext-core) as WebAssembly for the window: src/core-wasm/pkg.
// Needs once: `rustup target add wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version 0.2.130`.
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import path from 'node:path'

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)))
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: 'inherit' })

run('cargo', ['build', '-p', 'intertext-wasm', '--target', 'wasm32-unknown-unknown', '--release'])
run('wasm-bindgen', [
  '--target', 'web',
  '--out-dir', 'src/core-wasm/pkg',
  '--out-name', 'intertext_wasm',
  'target/wasm32-unknown-unknown/release/intertext_wasm.wasm',
])
