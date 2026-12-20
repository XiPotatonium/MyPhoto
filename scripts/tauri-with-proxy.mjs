#!/usr/bin/env node
/**
 * Tauri CLI 动态代理包装器：
 * - 若当前进程已手动设置 HTTP_PROXY / HTTPS_PROXY，直接沿用；
 * - 否则在 Windows 上动态读取系统代理（HKCU\...\Internet Settings）并做 150ms TCP 探活：
 *   • 代理已开启且端口确实在监听 → 仅向本次 Tauri 子进程注入 HTTP_PROXY / HTTPS_PROXY；
 *   • 代理已关闭或端口未监听 → 不注入任何代理变量，正常直连联网，永不挂起或报错。
 * - macOS / Linux 下直接透传执行。
 */

import { execFileSync, spawn } from 'node:child_process'
import { createRequire } from 'node:module'
import net from 'node:net'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const rootDir = path.resolve(__dirname, '..')
const require = createRequire(import.meta.url)

function hasExplicitProxyEnv(env) {
  return Boolean(
    env.HTTP_PROXY ||
      env.http_proxy ||
      env.HTTPS_PROXY ||
      env.https_proxy ||
      env.ALL_PROXY ||
      env.all_proxy,
  )
}

/** 解析 Windows 注册表中的 ProxyServer 字符串（支持 `127.0.0.1:7890` 或 `http=127.0.0.1:7890;https=...`） */
function parseWindowsProxyServer(raw) {
  const trimmed = raw.trim()
  if (!trimmed) return null

  let candidate = trimmed
  let defaultScheme = 'http'
  if (trimmed.includes('=')) {
    const map = Object.fromEntries(
      trimmed
        .split(';')
        .map(part => part.trim())
        .filter(Boolean)
        .map(part => {
          const idx = part.indexOf('=')
          return idx > 0 ? [part.slice(0, idx).toLowerCase(), part.slice(idx + 1)] : ['', '']
        }),
    )
    if (map.https || map.http) {
      candidate = map.https || map.http
      defaultScheme = 'http'
    } else if (map.socks) {
      candidate = map.socks
      defaultScheme = 'socks5'
    } else {
      candidate = ''
    }
  }
  if (!candidate) return null

  const normalized = /^[a-z0-9+.-]+:\/\//i.test(candidate)
    ? candidate
    : `${defaultScheme}://${candidate}`
  try {
    const url = new URL(normalized)
    const defaultPort = url.protocol === 'https:' ? 443 : url.protocol.startsWith('socks') ? 1080 : 80
    const port = Number(url.port || defaultPort)
    if (!url.hostname || !Number.isFinite(port) || port <= 0) return null
    return { url: `${url.protocol}//${url.host}`, host: url.hostname, port }
  } catch {
    return null
  }
}

function readWindowsSystemProxy() {
  if (process.platform !== 'win32') return null
  try {
    const output = execFileSync(
      'reg',
      [
        'query',
        'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings',
      ],
      { encoding: 'utf8', windowsHide: true, timeout: 1500 },
    )
    const enableMatch = output.match(/ProxyEnable\s+REG_DWORD\s+0x([0-9a-fA-F]+)/i)
    const enabled = enableMatch ? parseInt(enableMatch[1], 16) !== 0 : false
    if (!enabled) return null

    const serverMatch = output.match(/ProxyServer\s+REG_SZ\s+(.+)/i)
    if (!serverMatch) return null
    return parseWindowsProxyServer(serverMatch[1])
  } catch {
    return null
  }
}

function isTcpPortReachable(host, port, timeoutMs = 150) {
  return new Promise(resolve => {
    const socket = net.createConnection({ host, port })
    let settled = false
    const finish = ok => {
      if (settled) return
      settled = true
      socket.destroy()
      resolve(ok)
    }
    socket.setTimeout(timeoutMs)
    socket.once('connect', () => finish(true))
    socket.once('timeout', () => finish(false))
    socket.once('error', () => finish(false))
  })
}

async function resolveChildEnv() {
  const env = { ...process.env }
  if (hasExplicitProxyEnv(env)) {
    return env
  }

  const sysProxy = readWindowsSystemProxy()
  if (sysProxy) {
    const alive = await isTcpPortReachable(sysProxy.host, sysProxy.port)
    if (alive) {
      env.HTTP_PROXY = sysProxy.url
      env.HTTPS_PROXY = sysProxy.url
      env.http_proxy = sysProxy.url
      env.https_proxy = sysProxy.url
      // 保留本地回环地址直连，避免干扰 Vite dev server / Tauri IPC
      env.NO_PROXY = env.NO_PROXY || 'localhost,127.0.0.1,::1'
      env.no_proxy = env.no_proxy || env.NO_PROXY
      console.log(`[tauri] 检测到 Windows 系统代理且端口可达，本次构建自动使用: ${sysProxy.url}`)
    } else {
      console.log(`[tauri] 系统代理 ${sysProxy.url} 未在监听，已自动回退直连模式`)
    }
  }
  return env
}

async function main() {
  const env = await resolveChildEnv()
  const args = process.argv.slice(2)
  const tauriCliEntry = require.resolve('@tauri-apps/cli/tauri.js')

  const child = spawn(process.execPath, [tauriCliEntry, ...args], {
    cwd: rootDir,
    env,
    stdio: 'inherit',
  })

  child.on('error', err => {
    console.error('[tauri] 启动子进程失败:', err)
    process.exit(1)
  })
  child.on('exit', (code, signal) => {
    if (signal) process.kill(process.pid, signal)
    process.exit(code ?? 1)
  })
}

main().catch(err => {
  console.error('[tauri] 启动失败:', err)
  process.exit(1)
})
