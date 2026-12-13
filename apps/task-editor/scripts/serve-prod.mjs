#!/usr/bin/env node
/**
 * Hardened production static server for AIMEtherCAT TaskEditor.
 *
 * Security invariants:
 * - Serves ONLY the pre-built production bundle in `dist/` (never Vite dev server).
 * - Strictly binds to `127.0.0.1` (refuses `0.0.0.0` or any non-loopback address).
 * - Accepts only GET / HEAD requests (no write or admin endpoints).
 * - Enforces path traversal containment and baseline security headers.
 */

import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const APP_ROOT = path.resolve(__dirname, '..')
const DIST_DIR = path.join(APP_ROOT, 'dist')
const INDEX_HTML = path.join(DIST_DIR, 'index.html')

const ALLOWED_HOST = '127.0.0.1'
const requestedHost = (process.env.HOST ?? ALLOWED_HOST).trim()
if (requestedHost !== ALLOWED_HOST) {
  console.error(
    `[SECURITY] Refusing to bind to "${requestedHost}". Production server is strictly locked to ${ALLOWED_HOST}.`,
  )
  process.exit(1)
}

const parsedPort = Number.parseInt(process.env.PORT ?? '4173', 10)
if (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535) {
  console.error(`[ERROR] Invalid PORT value: "${process.env.PORT}". Expected 1-65535.`)
  process.exit(1)
}
const PORT = parsedPort

if (!fs.existsSync(INDEX_HTML)) {
  console.error(
    `[ERROR] Production bundle not found at "${INDEX_HTML}". Run "npm run build" before starting.`,
  )
  process.exit(1)
}

const MIME_TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
  '.yaml': 'text/yaml; charset=utf-8',
  '.yml': 'text/yaml; charset=utf-8',
}

const SECURITY_HEADERS = {
  'X-Content-Type-Options': 'nosniff',
  'X-Frame-Options': 'DENY',
  'Referrer-Policy': 'no-referrer',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
  'Content-Security-Policy': [
    "default-src 'self'",
    "script-src 'self'",
    "style-src 'self' 'unsafe-inline' https://fonts.googleapis.com",
    "font-src 'self' https://fonts.gstatic.com data:",
    "img-src 'self' data:",
    "connect-src 'self'",
    "object-src 'none'",
    "base-uri 'self'",
    "frame-ancestors 'none'",
  ].join('; '),
}

function sendText(res, statusCode, message) {
  res.writeHead(statusCode, {
    ...SECURITY_HEADERS,
    'Content-Type': 'text/plain; charset=utf-8',
    'Cache-Control': 'no-store',
  })
  res.end(message)
}

function resolveSafeFile(urlPath) {
  let decoded
  try {
    decoded = decodeURIComponent(urlPath)
  } catch {
    return null
  }
  if (decoded.includes('\0') || decoded.includes('\\')) return null

  const rawSegments = decoded.split('/').filter(Boolean)
  if (rawSegments.some((seg) => seg === '.' || seg === '..' || seg.startsWith('.'))) {
    return null
  }

  const normalized = path.posix.normalize(decoded)
  const segments = normalized.split('/').filter(Boolean)
  if (segments.some((seg) => seg === '..' || seg.startsWith('.'))) {
    return null
  }

  const relativePath = segments.length === 0 ? 'index.html' : segments.join(path.sep)
  const candidate = path.resolve(DIST_DIR, relativePath)
  const relToDist = path.relative(DIST_DIR, candidate)
  if (relToDist.startsWith('..') || path.isAbsolute(relToDist)) {
    return null
  }

  if (fs.existsSync(candidate) && fs.statSync(candidate).isFile()) {
    return candidate
  }

  // SPA fallback only for extensionless navigation routes
  if (!path.extname(relativePath)) {
    return INDEX_HTML
  }

  return undefined
}

const server = http.createServer((req, res) => {
  const method = req.method ?? 'GET'
  if (method !== 'GET' && method !== 'HEAD') {
    res.setHeader('Allow', 'GET, HEAD')
    sendText(res, 405, 'Method Not Allowed')
    return
  }

  let pathname
  try {
    pathname = new URL(req.url ?? '/', `http://${ALLOWED_HOST}:${PORT}`).pathname
  } catch {
    sendText(res, 400, 'Bad Request')
    return
  }

  const filePath = resolveSafeFile(pathname)
  if (filePath === null) {
    sendText(res, 403, 'Forbidden')
    return
  }
  if (filePath === undefined) {
    sendText(res, 404, 'Not Found')
    return
  }

  const ext = path.extname(filePath).toLowerCase()
  const contentType = MIME_TYPES[ext] ?? 'application/octet-stream'
  const isAsset = path.relative(DIST_DIR, filePath).split(path.sep)[0] === 'assets'
  const cacheControl = isAsset ? 'public, max-age=31536000, immutable' : 'no-cache'

  fs.stat(filePath, (statErr, stat) => {
    if (statErr || !stat.isFile()) {
      sendText(res, 404, 'Not Found')
      return
    }
    res.writeHead(200, {
      ...SECURITY_HEADERS,
      'Content-Type': contentType,
      'Content-Length': stat.size,
      'Cache-Control': cacheControl,
    })
    if (method === 'HEAD') {
      res.end()
      return
    }
    const stream = fs.createReadStream(filePath)
    stream.on('error', () => {
      if (!res.headersSent) {
        sendText(res, 500, 'Internal Server Error')
      } else {
        res.destroy()
      }
    })
    stream.pipe(res)
  })
})

server.on('error', (err) => {
  console.error(`[ERROR] Failed to start production server on http://${ALLOWED_HOST}:${PORT}: ${err.message}`)
  process.exit(1)
})

server.listen(PORT, ALLOWED_HOST, () => {
  console.log(`[PROD] AIMEtherCAT TaskEditor serving ${DIST_DIR} at http://${ALLOWED_HOST}:${PORT}`)
})

function shutdown(signal) {
  console.log(`[PROD] Received ${signal}, shutting down...`)
  server.close(() => process.exit(0))
  setTimeout(() => process.exit(0), 3000).unref()
}

process.on('SIGINT', () => shutdown('SIGINT'))
process.on('SIGTERM', () => shutdown('SIGTERM'))
