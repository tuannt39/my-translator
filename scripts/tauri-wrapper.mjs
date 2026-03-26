#!/usr/bin/env node

import { spawn } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const binName = process.platform === 'win32' ? 'tauri.cmd' : 'tauri';
const tauriBin = path.join(repoRoot, 'node_modules', '.bin', binName);
const args = process.argv.slice(2);
const env = { ...process.env };

if (process.platform === 'linux' && env.NO_STRIP == null) {
  env.NO_STRIP = '1';
  console.log('[tauri-wrapper] Linux detected, setting NO_STRIP=1 for linuxdeploy compatibility.');
}

const child = spawn(tauriBin, args, {
  cwd: repoRoot,
  stdio: 'inherit',
  env,
});

child.on('exit', (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
    return;
  }

  process.exit(code ?? 1);
});

child.on('error', (error) => {
  console.error('[tauri-wrapper] Failed to launch Tauri CLI:', error.message);
  process.exit(1);
});
