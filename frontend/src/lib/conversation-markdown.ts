import type { HistoryMessage } from '../api/types'

const roleLabels = new Map([['user', '用户'], ['assistant', '助手'], ['tool', '工具']])

function codeBlock(text: string, language: string): string {
  let length = 3
  for (const match of text.matchAll(/`+/g)) length = Math.max(length, match[0].length + 1)
  const fence = '`'.repeat(length)
  return `${fence}${language}\n${text}\n${fence}`
}

export function conversationMarkdown(title: string, messages: HistoryMessage[]): string {
  const sections = [`# ${title.replace(/[\r\n]+/g, ' ').replace(/[\\`*_\[\]<>#]/g, '\\$&')}`]
  for (const message of messages) {
    const role = roleLabels.get(message.role)
    if (!role || message.internal) continue
    const lines = [`## ${role}`]
    if (message.reasoning) lines.push('### 思考', codeBlock(message.reasoning, 'text'))
    if (message.content) {
      lines.push(message.role === 'tool' ? codeBlock(message.content, 'text') : message.content)
    }
    if (message.tool_calls?.length) {
      lines.push('### 工具调用', codeBlock(JSON.stringify(message.tool_calls, null, 2), 'json'))
    }
    if (message.error) lines.push(`> 回复未完成：${message.error.replace(/\r?\n/g, '\n> ')}`)
    if (message.stopped) lines.push('> 已停止生成')
    sections.push(lines.join('\n\n'))
  }
  return sections.join('\n\n') + '\n'
}

export function conversationFilename(title: string): string {
  const stem = title.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '_').trim().replace(/[. ]+$/, '')
  const safe = /^(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:\.|$)/i.test(stem) ? `_${stem}` : stem
  return `${safe || '对话'}.md`
}

export function downloadConversationMarkdown(title: string, messages: HistoryMessage[]): void {
  const url = URL.createObjectURL(new Blob([conversationMarkdown(title, messages)], { type: 'text/markdown;charset=utf-8' }))
  const link = document.createElement('a')
  link.href = url
  link.download = conversationFilename(title)
  document.body.appendChild(link)
  link.click()
  link.remove()
  window.setTimeout(() => URL.revokeObjectURL(url), 1000)
}
