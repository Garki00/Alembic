// Markdown rendering with GitHub-flavored syntax, raw HTML blocks, math,
// footnotes, task lists and Mermaid. The sanitized HTML is converted into Vue
// VNodes so the document is a component tree instead of one `v-html` blob.

import { h, type VNodeChild } from 'vue'
import MarkdownIt from 'markdown-it'
import katex from '@vscode/markdown-it-katex'
import taskLists from 'markdown-it-task-lists'
import footnote from 'markdown-it-footnote'
import superscript from 'markdown-it-sup'
import subscript from 'markdown-it-sub'
import DOMPurify from 'dompurify'
import hljs from 'highlight.js/lib/common'
import powershell from 'highlight.js/lib/languages/powershell'
import CodeBlock from '../components/CodeBlock.vue'
import MermaidBlock from '../components/MermaidBlock.vue'
import RawHtml from '../components/RawHtml.vue'

hljs.registerLanguage('powershell', powershell)

const md = new MarkdownIt({
  html: true,
  linkify: true,
  breaks: true,
  typographer: false,
})

const interop = <T,>(plugin: T): T => (plugin as unknown as { default?: T }).default ?? plugin

/** One fenced code block held outside the sanitized HTML while it is converted to a component. */
interface CodeBlockData {
  language: string
  code: string
}

interface MarkdownEnv {
  codeBlocks?: CodeBlockData[]
  [key: string]: unknown
  [key: symbol]: unknown
}

interface RenderContext {
  mermaidCounter: { value: number }
  blockCounter: { value: number }
  codeBlocks: readonly CodeBlockData[]
}

md.use(interop(katex), {
  throwOnError: false,
  enableMathBlockInHtml: true,
  enableMathInlineInHtml: true,
})
md.use(interop(taskLists), { enabled: false, label: false })
md.use(interop(footnote))
md.use(interop(superscript))
md.use(interop(subscript))

const purifyConfig = {
  ADD_ATTR: ['data-file', 'data-code-block', 'target'],
  USE_PROFILES: { html: true, mathMl: true, svg: true },
  FORBID_TAGS: ['style', 'script', 'iframe', 'object', 'embed', 'form'],
  // Keep links to safe schemes and relative anchors; data: links are not needed.
  ALLOWED_URI_REGEXP: /^(?:(?:(?:f|ht)tps?|mailto|tel):|[^a-z]|[a-z+.\-]+(?:[^a-z+.\-:]|$))/i,
}

const defaultFence = md.renderer.rules.fence

md.renderer.rules.fence = (tokens, idx, options, env, self) => {
  const token = tokens[idx]
  const language = token.info.trim().split(/\s+/)[0].toLowerCase()
  if (language === 'mermaid') {
    return `<div class="mermaid">${escapeHtml(token.content)}</div>`
  }
  // Carry code through an index instead of an attribute: the fence body can be
  // arbitrarily large, and Vue renders the copyable block as a component.
  const holder = env as MarkdownEnv | undefined
  if (holder === undefined) {
    if (defaultFence) return defaultFence(tokens, idx, options, env, self)
    return `<pre><code>${escapeHtml(token.content)}</code></pre>`
  }
  const blocks = holder.codeBlocks ?? (holder.codeBlocks = [])
  const index = blocks.push({ language, code: token.content }) - 1
  return `<div data-code-block="${index}"></div>`
}

function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (char) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  }[char] as string))
}

function looksLikeFilePath(text: unknown, requireExtension = false): boolean {
  const value = String(text || '').trim()
  if (!value || /\s/.test(value) || /^https?:\/\//i.test(value)) return false
  const base = value.replace(/\\/g, '/').split('/').pop() || ''
  const hasExtension = /^[\w.-]+\.(?:md|markdown|txt|py|js|ts|tsx|jsx|vue|json|ya?ml|toml|css|html|sh|ps1|go|rs|java|c|cpp|h|sql|ini|env|log|csv)$/i.test(base)
  if (requireExtension) return hasExtension
  if (/[\\/]/.test(value)) return true
  return hasExtension
}

// Inline code that looks like a workspace path stays clickable.
md.renderer.rules.code_inline = (tokens, idx) => {
  const token = tokens[idx]
  const file = looksLikeFilePath(token.content)
    ? ` data-file="${escapeHtml(token.content)}"`
    : ''
  return `<code${file}>${escapeHtml(token.content)}</code>`
}

// Bare workspace paths (not markdown links) become preview links as well.
md.renderer.rules.text = (tokens, idx) => (
  escapeHtml(String(tokens[idx].content)).replace(
    /(^|[\s(（])([^\s<>"'`，。；：！？、()（）[\]【】]+)(?=$|[\s)）.,;:!?，。；：！？、])/g,
    (match, prefix: string, value: string) => {
      const trailing = /[.,;:!?]+$/.exec(value)
      const tail = trailing ? trailing[0] : ''
      const path = tail ? value.slice(0, -tail.length) : value
      if (!looksLikeFilePath(path, true)) return match
      return `${prefix}<a href="#" data-file="${path}">${path}</a>${tail}`
    },
  )
)

md.renderer.rules.link_open = (tokens, idx, options, _env, self) => {
  const token = tokens[idx]
  const href = String(token.attrGet('href') || '')
  if (/^https?:\/\//i.test(href)) {
    token.attrSet('target', '_blank')
    token.attrSet('rel', 'noopener noreferrer')
  } else if (looksLikeFilePath(href)) {
    token.attrSet('data-file', href)
    token.attrSet('href', '#')
  }
  return self.renderToken(tokens, idx, options)
}

const XHTML_NAMESPACE = 'http://www.w3.org/1999/xhtml'
const SVG_NAMESPACE = 'http://www.w3.org/2000/svg'

function elementProps(element: Element): Record<string, string | boolean> {
  const props: Record<string, string | boolean> = {}
  for (const attribute of Array.from(element.attributes)) {
    props[attribute.name] = attribute.value
  }
  if (element.tagName === 'INPUT') {
    props.checked = element.hasAttribute('checked')
    props.disabled = element.hasAttribute('disabled')
  }
  return props
}

function convertChildren(element: ParentNode, context: RenderContext): VNodeChild[] {
  const children: VNodeChild[] = []
  for (const child of Array.from(element.childNodes)) {
    const converted = convertNode(child, context)
    if (converted !== null) children.push(converted)
  }
  return children
}

function renderCodeBlock(block: CodeBlockData, key: string, context: RenderContext): VNodeChild {
  const props = { ...block, key }
  // 长代码块在流式响应中会反复解析，保留纯文本以限制主线程开销。
  if (block.code.length > 30_000 || !block.language || !hljs.getLanguage(block.language)) {
    return h(CodeBlock, props)
  }
  const { value } = hljs.highlight(block.code, { language: block.language, ignoreIllegals: true })
  const tokens = DOMPurify.sanitize(value, {
    ALLOWED_TAGS: ['span'],
    ALLOWED_ATTR: ['class'],
    RETURN_DOM_FRAGMENT: true,
  })
  if (!tokens) return h(CodeBlock, props)
  const children = convertChildren(tokens, context)
  return h(CodeBlock, props, { default: () => children })
}

function convertNode(node: Node, context: RenderContext): VNodeChild | null {
  if (node.nodeType === Node.TEXT_NODE) return node.textContent || ''
  if (node.nodeType !== Node.ELEMENT_NODE) return null
  const element = node as Element
  if (element.classList.contains('mermaid')) {
    const key = `mermaid-${context.mermaidCounter.value += 1}`
    return h(MermaidBlock, { code: element.textContent || '', key })
  }
  const codeIndex = element.getAttribute('data-code-block')
  if (codeIndex !== null) {
    const block = context.codeBlocks[Number(codeIndex)]
    if (block === undefined) return null
    return renderCodeBlock(block, `code-${codeIndex}`, context)
  }
  // Indented fences and raw HTML <pre><code> blocks reach the renderer without
  // the fence hook; keep the same header and copy action for them.
  if (element.tagName === 'PRE') {
    const codeElement = Array.from(element.children).find((child) => child.tagName === 'CODE')
    if (codeElement !== undefined) {
      const className = codeElement.getAttribute('class') || ''
      const match = /(?:^|\s)(?:language|lang)-([\w.+-]+)/i.exec(className)
      return renderCodeBlock({
        language: match ? match[1].toLowerCase() : '',
        code: codeElement.textContent || '',
      }, `pre-${context.blockCounter.value += 1}`, context)
    }
  }
  // KaTeX uses inline SVG for radicals, stretchy braces and other glyphs whose
  // layout depends on the exact parent box. Wrapping them in RawHtml's extra
  // span breaks CSS `height: inherit`, collapsing the glyph to a hairline.
  // Recreate SVG nodes directly so Vue keeps the real SVG namespace.
  if (element.namespaceURI === SVG_NAMESPACE) {
    return h(
      element.tagName.toLowerCase(),
      elementProps(element),
      convertChildren(element, context),
    )
  }
  // Other foreign content (MathML) stays as one scoped fragment; it is hidden
  // from the visual layer by KaTeX's own CSS, so the wrapper is harmless.
  if (element.namespaceURI && element.namespaceURI !== XHTML_NAMESPACE) {
    return h(RawHtml, { html: element.outerHTML })
  }
  return h(
    element.tagName.toLowerCase(),
    elementProps(element),
    convertChildren(element, context),
  )
}

function htmlToNodes(html: string, context: RenderContext): VNodeChild[] {
  const template = document.createElement('template')
  template.innerHTML = html
  const nodes: VNodeChild[] = []
  for (const child of Array.from(template.content.childNodes)) {
    const converted = convertNode(child, context)
    if (converted !== null) nodes.push(converted)
  }
  return nodes
}

/** Parse Markdown into a Vue VNode tree. Raw HTML is sanitized first. */
export function renderMarkdownNodes(source: unknown): VNodeChild[] {
  if (!source) return []
  const normalized = String(source).replace(/\u0000/g, '').replace(/\r\n?/g, '\n')
  try {
    const env: MarkdownEnv = {}
    const rendered = md.render(normalized, env)
    return htmlToNodes(
      DOMPurify.sanitize(rendered, purifyConfig),
      { mermaidCounter: { value: 0 }, blockCounter: { value: 0 }, codeBlocks: env.codeBlocks ?? [] },
    )
  } catch {
    // Never inject unsanitized text when parsing fails.
    return [normalized]
  }
}
