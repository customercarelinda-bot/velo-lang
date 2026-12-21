import { invoke } from '@tauri-apps/api/core'
import { createElement, ChevronRight, Play, Plus, Square, Trash2 } from 'lucide'
import './samples.css'

type Hooks = {
  prepare: () => Promise<string>
  finish: () => void
  output: (text: string, err?: boolean) => void
  error: (text: string) => void
}
type Result = {
  code: number, elapsed: number, peak: number, compile: number,
  stdout: string, stderr: string, timed_out: boolean
}
type Verdict = 'AC' | 'WA' | 'RE' | 'TLE'
type Test = {
  input: string, expected: string, expanded?: boolean, running?: boolean,
  result?: { verdict: Verdict, ms: number, kb: number, diff?: HTMLElement, error: string }
}
type Group = { cases: Test[], limit: number, status?: string }

function node<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = '') {
  const el = document.createElement(tag)
  if (cls) el.className = cls
  if (text) el.textContent = text
  return el
}

function icon(shape: Parameters<typeof createElement>[0]) {
  const svg = createElement(shape)
  svg.setAttribute('width', '15')
  svg.setAttribute('height', '15')
  svg.setAttribute('aria-hidden', 'true')
  return svg
}

function button(shape: Parameters<typeof createElement>[0], label: string, click: () => void, visible = false) {
  const btn = node('button')
  btn.type = 'button'
  btn.title = label
  btn.setAttribute('aria-label', label)
  btn.append(icon(shape))
  if (visible) btn.append(label)
  btn.onclick = click
  return btn
}

function storageKey(path: string) {
  return 'velo.samples.1.' + path.replaceAll('\\', '/').toLowerCase()
}

function defaults(path: string): Test[] {
  if (/[/\\](示例|examples)[/\\]/i.test(path)) {
    const file = path.split(/[/\\]/).pop()?.toLowerCase()
    if (file === 'contest.vl' || file === 'add.vl') {
      return [{input: '1 2', expected: '3'}, {input: '-7 12', expected: '5'}]
    }
    const expected: Record<string, string> = {
      'fibonacci.vl': [0, 1, 1, 2, 3, 5, 8, 13, 21, 34].map((v, i) => 'F(' + i + ') = ' + v).join('\n'),
      'algo.vl': '29\n14\ntrue',
      'sort.vl': '-2\n0\n3\n5\n5\n9',
      'pipeline.vl': '[1, 4, 8]\n20\n[4, -3, 8, 0, 1]\n[1, 0, 8, -3, 4]',
      'debug.vl': '调试 Velo 1.25 105',
      'profile.vl': '842311655',
    }
    if (file && expected[file]) return [{ input: '', expected: expected[file] }]
  }
  return [{ input: '', expected: '' }]
}

function read(path: string): Group {
  try {
    const stored = JSON.parse(localStorage.getItem(storageKey(path)) ?? 'null')
    if (stored && Array.isArray(stored.cases) && Number.isInteger(stored.limit)
        && stored.limit >= 1 && stored.limit <= 600000
        && stored.cases.every((t: Test) => typeof t.input === 'string' && typeof t.expected === 'string')) {
      return { limit: stored.limit, cases: stored.cases.map(({input, expected}: Test) => ({input, expected})) }
    }
  } catch { /* a corrupt or inaccessible browser store mustn't stop the editor */ }
  return { limit: 2000, cases: defaults(path) }
}

// Normalize platform line endings and the optional final newline only.
// Interior blank lines and trailing spaces remain significant.
function normalize(text: string) {
  return text.replace(/\r\n?/g, '\n').replace(/\n$/, '')
}

function difference(expected: string, actual: string) {
  const box = node('div', 'sample-diff')
  let at = 0, line = 1, column = 1
  while (at < expected.length && expected[at] === actual[at]) {
    if (expected[at] === '\n') { line++; column = 1 }
    else if (!/[\uDC00-\uDFFF]/.test(expected[at])) column++
    at++
  }
  if (at && /[\uD800-\uDBFF]/.test(expected[at - 1])) { at--; column-- }
  box.append(node('div', '', '首处差异 · 第 ' + line + ' 行，第 ' + column + ' 列'))
  function excerpt(label: string, value: string, color: string) {
    const row = node('pre', color)
    const end = at + ((value.codePointAt(at) ?? 0) > 65535 ? 2 : 1)
    row.append(node('b', '', label + ' '), (at > 42 ? '…' : '') + value.slice(Math.max(0, at - 42), at))
    const symbol = value.slice(at, end).replace(' ', '·').replace('\n', '↵').replace('\t', '⇥')
    row.append(node('mark', '', symbol || 'EOF'), value.slice(end, end + 60), value.length > end + 60 ? '…' : '')
    box.append(row)
  }
  excerpt('预期', expected, 'sample-good')
  excerpt('实际', actual, 'sample-bad')
  return box
}

export class Samples {
  private path = ''
  private group: Group = { limit: 2000, cases: [] }
  private groups = new Map<string, Group>()
  private busy = false
  private acquired = false
  private stopped = false
  private unavailable = false

  constructor(private root: HTMLElement, private hooks: Hooks) {
    this.open('')
  }

  open(path: string) {
    this.path = path
    const key = storageKey(path)
    this.group = this.groups.get(key) ?? read(path)
    this.groups.set(key, this.group)
    this.render()
  }

  private save() {
    if (!this.path) return
    const { limit, cases } = this.group
    try {
      localStorage.setItem(storageKey(this.path), JSON.stringify({
        limit, cases: cases.map(({input, expected}) => ({input, expected})),
      }))
    } catch {
      if (!this.unavailable) this.hooks.error('本地空间不足，本次样例仅保留到窗口关闭。')
      this.unavailable = true
    }
  }

  async stop() {
    if (!this.busy) return
    this.stopped = true
    if (this.acquired) {
      try { await invoke('stop') }
      catch (e) { this.hooks.error(String(e)) }
    }
  }

  private async judge() {
    const group = this.group
    if (this.busy || !group.cases.length) return
    this.busy = true
    this.stopped = false
    this.render()
    try {
      const path = await this.hooks.prepare()
      this.acquired = true
      if (this.stopped) return
      if (storageKey(this.path) === storageKey(path) && this.group !== group) {
        this.group = group
        this.groups.set(storageKey(path), group)
        this.save()
      }
      const execute = (action: string, input: string) =>
        invoke<Result>('execute', {action, path, mode: 'fast', input, timeoutMs: group.limit})
      for (const test of group.cases) {
        test.result = undefined
        test.running = false
      }
      group.status = '编译中 · AOT --fast'
      this.render()
      const built = await execute('build', '')
      if (this.stopped || built.code === 130) { this.stopped = true; return }
      if (built.code !== 0) {
        group.status = 'CE · 编译失败'
        this.hooks.output(built.stderr || built.stdout || '编译失败\n', true)
        return
      }
      let passed = 0
      for (const [index, test] of group.cases.entries()) {
        if (this.stopped) return
        group.status = '运行中 · ' + (index + 1) + ' / ' + group.cases.length
        test.running = true
        this.render()
        const res = await execute('sample', test.input)
        test.running = false
        if (this.stopped || res.code === 130) { this.stopped = true; return }
        const actual = normalize(res.stdout)
        const expected = normalize(test.expected)
        const verdict = res.timed_out ? 'TLE' : res.code !== 0 ? 'RE'
          : expected === actual ? 'AC' : 'WA'
        test.result = {
          verdict, ms: res.elapsed, kb: res.peak,
          diff: verdict === 'WA' ? difference(expected, actual) : undefined,
          error: res.stderr.slice(0, 1500) || '程序退出码 ' + res.code,
        }
        if (verdict === 'AC') passed++
        else test.expanded = true
        if (verdict === 'RE') this.hooks.output('样例 ' + (index + 1) + ' · ' + test.result.error + '\n', true)
      }
      group.status = '通过 ' + passed + ' / ' + group.cases.length + '   ·   编译 ' + built.compile.toFixed(1) + ' ms'
    } catch (err) {
      if (!this.stopped) {
        group.status = '对拍未完成'
        this.hooks.error(String(err))
      }
    } finally {
      if (this.stopped) group.status = '已停止'
      for (const test of group.cases) test.running = false
      if (this.acquired) this.hooks.finish()
      this.acquired = false
      this.busy = false
      this.render()
    }
  }

  private row(test: Test, index: number) {
    const el = node('details', 'sample-case')
    el.open = test.expanded ?? index === 0
    el.ontoggle = () => { if (el.isConnected) test.expanded = el.open }
    const head = node('summary')
    const {result} = test
    const name = node('span', 'sample-name', '样例 ' + (index + 1))
    if (result) {
      const cost = node('small', 'sample-cost', result.ms.toFixed(2) + ' ms  ·  ' + result.kb.toLocaleString() + ' KB')
      name.append(cost)
    }
    head.append(icon(ChevronRight), name)
    const state = node('span', 'sample-status', test.running ? '运行中' : result?.verdict ?? '')
    if (result) state.classList.add(result.verdict === 'AC' ? 'sample-good' : 'sample-bad')
    head.append(state)
    const remove = button(Trash2, '删除样例 ' + (index + 1), () => {
      this.group.cases.splice(index, 1)
      this.group.status = undefined
      this.save()
      this.render()
    })
    remove.disabled = this.busy
    remove.addEventListener('click', e => e.preventDefault())
    head.append(remove)
    el.append(head)
    for (const field of ['input', 'expected'] as const) {
      const label = node('label', '', field === 'input' ? '标准输入' : '期望输出')
      const area = node('textarea')
      area.rows = Math.max(2, Math.min(6, test[field].split('\n', 6).length))
      area.spellcheck = false
      area.readOnly = this.busy
      area.value = test[field]
      area.placeholder = field === 'input' ? '无输入时留空' : '无输出时留空'
      area.oninput = () => {
        test[field] = area.value
        if (test.result || this.group.status) {
          test.result = undefined
          this.group.status = undefined
          el.querySelectorAll('.sample-cost,.sample-diff,.sample-error').forEach(n => n.remove())
          state.textContent = ''
          const status = this.root.querySelector('.sample-progress')
          if (status) status.textContent = '样例已修改'
        }
        this.save()
      }
      label.append(area)
      el.append(label)
    }
    if (result?.diff) el.append(result.diff)
    if (result?.verdict === 'RE' || result?.verdict === 'TLE') {
      el.append(node('pre', 'sample-error sample-bad', result.error))
    }
    return el
  }

  private render() {
    const { cases, limit, status } = this.group
    const scroll = this.root.querySelector('.sample-list')?.scrollTop ?? 0
    const head = node('div', 'sample-heading')
    const add = button(Plus, '添加样例', () => {
      cases.push({input: '', expected: '', expanded: true})
      this.group.status = undefined
      this.save()
      this.render()
      const area = this.root.querySelector<HTMLTextAreaElement>('.sample-case:last-child textarea')
      area?.focus()
    })
    add.disabled = this.busy
    head.append('试题样例', node('span', '', String(cases.length)), add)
    const tools = node('div', 'sample-controls')
    const time = node('input')
    time.type = 'number'
    time.min = '1'
    time.max = '600000'
    time.value = String(limit)
    time.title = '每组时间限制（毫秒）'
    time.setAttribute('aria-label', time.title)
    time.disabled = this.busy
    time.onchange = () => {
      this.group.limit = Math.max(1, Math.min(600000, Math.round(time.valueAsNumber) || limit))
      time.value = String(this.group.limit)
      this.save()
    }
    const run = this.busy ? button(Square, '停止', () => void this.stop(), true)
      : button(Play, '一键对拍', () => void this.judge(), true)
    run.className = this.busy ? 'sample-stop' : 'sample-run'
    run.disabled = !cases.length && !this.busy
    run.title = this.busy ? '停止当前对拍' : '使用 --fast 编译。仅运行可信代码和已验证下标的输入。'
    tools.append(time, 'ms', run)
    const progress = node('div', 'sample-progress', status ?? '统一换行符，忽略末尾一个换行')
    progress.setAttribute('aria-live', 'polite')
    const list = node('div', 'sample-list')
    for (const [index, test] of cases.entries()) list.append(this.row(test, index))
    if (!cases.length) {
      const another = button(Plus, '添加第一组样例', () => add.click(), true)
      another.className = 'sample-empty'
      list.append(another)
    }
    this.root.replaceChildren(head, tools, progress, list)
    list.scrollTop = scroll
  }
}
