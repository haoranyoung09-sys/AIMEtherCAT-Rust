#!/usr/bin/env node
/**
 * Rebuild AIMEtherCAT TaskEditor and restart the local production server on 127.0.0.1.
 *
 * Usage:
 *   node scripts/restart-prod.mjs [--port 4173] [--skip-test]
 */

import { spawn, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const APP_ROOT = path.resolve(__dirname, '..')
const REPO_ROOT = path.resolve(APP_ROOT, '..', '..')
const RUN_DIR = path.join(REPO_ROOT, '.run')
const PID_FILE = path.join(RUN_DIR, 'task-editor.pid')
const LOG_FILE = path.join(RUN_DIR, 'task-editor.log')
const HOST = '127.0.0.1'

const args = process.argv.slice(2)
let port = Number.parseInt(process.env.PORT ?? '4173', 10)
let skipTest = false

for (let i = 0; i < args.length; i++) {
  if (args[i] === '--port' && args[i + 1]) {
    port = Number.parseInt(args[++i], 10)
  } else if (args[i] === '--skip-test') {
    skipTest = true
  }
}

if (!Number.isInteger(port) || port < 1 || port > 65535) {
  console.error(`[ERROR] Invalid port: ${port}`)
  process.exit(1)
}

const npmCmd = process.platform === 'win32' ? 'npm.cmd' : 'npm'

function runNpm(npmArgs) {
  const res = spawnSync(npmCmd, npmArgs, {
    cwd: APP_ROOT,
    stdio: 'inherit',
    shell: process.platform === 'win32',
  })
  if (res.status !== 0) {
    process.exit(res.status ?? 1)
  }
}

if (!skipTest) {
  console.log('[PROD] Running protocol tests...')
  runNpm(['test'])
}

console.log('[PROD] Building production bundle (vue-tsc && vite build)...')
runNpm(['run', 'build'])

fs.mkdirSync(RUN_DIR, { recursive: true })

if (fs.existsSync(PID_FILE)) {
  const oldPid = Number.parseInt(fs.readFileSync(PID_FILE, 'utf8').trim(), 10)
  if (Number.isInteger(oldPid) && oldPid > 0) {
    try {
      process.kill(oldPid, 'SIGTERM')
      console.log(`[PROD] Stopped previous server process (PID ${oldPid}).`)
      await new Promise((r) => setTimeout(r, 150))
    } catch {
      // Already exited
    }
  }
  try {
    fs.unlinkSync(PID_FILE)
  } catch {
    // Ignore
  }
}

const logFd = fs.openSync(LOG_FILE, 'a')
const child = spawn(process.execPath, [path.join(__dirname, 'serve-prod.mjs')], {
  cwd: APP_ROOT,
  env: {
    ...process.env,
    HOST,
    PORT: String(port),
    NODE_ENV: 'production',
  },
  detached: true,
  stdio: ['ignore', logFd, logFd],
})
child.unref()
fs.closeSync(logFd)

fs.writeFileSync(PID_FILE, `${child.pid}\n`, 'utf8')

function checkHealth() {
  return new Promise((resolve) => {
    const req = http.get(
      { host: HOST, port, path: '/', timeout: 1000 },
      (res) => {
        res.resume()
        resolve(res.statusCode === 200)
      },
    )
    req.on('error', () => resolve(false))
    req.on('timeout', () => {
      req.destroy()
      resolve(false)
    })
  })
}

let healthy = false
for (let attempt = 0; attempt < 20; attempt++) {
  if (await checkHealth()) {
    healthy = true
    break
  }
  await new Promise((r) => setTimeout(r, 150))
}

if (!healthy) {
  console.error(`[ERROR] Server failed health check on http://${HOST}:${port}. Check ${LOG_FILE}`)
  process.exit(1)
}

console.log(`[PROD] TaskEditor restarted in production mode: http://${HOST}:${port} (PID ${child.pid})`)
