import { test } from 'node:test'
import assert from 'node:assert/strict'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { dirname, join } from 'node:path'
import { build } from '../.zxcheck/node_modules/esbuild/lib/main.js'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const source = name => join(root, 'packages', name, 'src/index.ts')
const outfile = join(root, '.zxcheck', 'runtime-core.mjs')

await build({
  stdin: {
    contents: "export * from '@vue/runtime-core'",
    resolveDir: root,
    loader: 'ts',
  },
  bundle: true,
  format: 'esm',
  platform: 'node',
  outfile,
  logLevel: 'error',
  alias: {
    '@vue/runtime-core': source('runtime-core'),
    '@vue/reactivity': source('reactivity'),
    '@vue/shared': source('shared'),
  },
  define: {
    __DEV__: 'true',
    __TEST__: 'false',
    __BROWSER__: 'false',
    __GLOBAL__: 'false',
    __ESM_BUNDLER__: 'false',
    __ESM_BROWSER__: 'false',
    __CJS__: 'true',
    __SSR__: 'true',
    __COMPAT__: 'false',
    __FEATURE_SUSPENSE__: 'true',
    __FEATURE_OPTIONS_API__: 'true',
    __FEATURE_PROD_DEVTOOLS__: 'false',
    __FEATURE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
    __VERSION__: '"0.0.0"',
    __COMMIT__: '"check"',
  },
})

const vue = await import(pathToFileURL(outfile).href)
const { effectScope, onScopePause, onScopeResume } = vue

function tracked(scope) {
  const counts = { pause: 0, resume: 0 }
  scope.run(() => {
    onScopePause(() => counts.pause++)
    onScopeResume(() => counts.resume++)
  })
  return counts
}

test('callbacks run once per transition', () => {
  const scope = effectScope()
  const counts = tracked(scope)

  scope.resume()
  assert.deepEqual(counts, { pause: 0, resume: 0 })
  scope.pause()
  scope.pause()
  assert.deepEqual(counts, { pause: 1, resume: 0 })
  scope.resume()
  scope.resume()
  assert.deepEqual(counts, { pause: 1, resume: 1 })
  scope.pause()
  scope.resume()
  assert.deepEqual(counts, { pause: 2, resume: 2 })
})

test('every registered callback runs', () => {
  const scope = effectScope()
  const first = tracked(scope)
  const second = tracked(scope)

  scope.pause()
  scope.resume()
  assert.deepEqual(first, { pause: 1, resume: 1 })
  assert.deepEqual(second, { pause: 1, resume: 1 })
})

test('child scopes follow their parent, detached scopes do not', () => {
  const parent = effectScope()
  let child
  let detached
  parent.run(() => {
    child = effectScope()
    detached = effectScope(true)
  })
  const childCounts = tracked(child)
  const detachedCounts = tracked(detached)

  parent.pause()
  parent.resume()
  assert.deepEqual(childCounts, { pause: 1, resume: 1 })
  assert.deepEqual(detachedCounts, { pause: 0, resume: 0 })

  child.pause()
  parent.pause()
  assert.equal(childCounts.pause, 2)
  parent.resume()
  assert.equal(childCounts.resume, 2)
})

test('a stopped scope runs neither callback', () => {
  const scope = effectScope()
  const counts = tracked(scope)

  scope.stop()
  scope.pause()
  scope.resume()
  assert.deepEqual(counts, { pause: 0, resume: 0 })

  const paused = effectScope()
  const pausedCounts = tracked(paused)
  paused.pause()
  paused.stop()
  paused.resume()
  assert.deepEqual(pausedCounts, { pause: 1, resume: 0 })
})

test('registering without an active scope does nothing', () => {
  const originalWarn = console.warn
  console.warn = () => {}
  try {
    let calls = 0
    assert.doesNotThrow(() => onScopePause(() => calls++, true))
    assert.doesNotThrow(() => onScopeResume(() => calls++))
    const scope = effectScope()
    scope.pause()
    scope.resume()
    assert.equal(calls, 0)
  } finally {
    console.warn = originalWarn
  }
})
