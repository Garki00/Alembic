declare module 'markdown-it-task-lists' {
  interface TaskListOptions {
    enabled?: boolean
    label?: boolean
    labelAfter?: boolean
  }
  const plugin: (md: any, options?: TaskListOptions) => void
  export default plugin
}

declare module 'markdown-it-footnote' {
  const plugin: (md: any) => void
  export default plugin
}

declare module 'markdown-it-sup' {
  const plugin: (md: any) => void
  export default plugin
}

declare module 'markdown-it-sub' {
  const plugin: (md: any) => void
  export default plugin
}

declare module 'highlight.js/lib/common' {
  export { default } from 'highlight.js'
}
