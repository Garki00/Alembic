// Mermaid rendering with a serialized queue. The Markdown renderer passes the
// diagram source to MermaidBlock as a prop, so no source ever round-trips
// through an HTML attribute.

type MermaidApi = (typeof import('mermaid'))['default']

let loader: Promise<MermaidApi> | null = null
let configuredTheme = ''
let renderCounter = 0
let queue: Promise<void> = Promise.resolve()

function currentTheme(): 'light' | 'dark' {
  return document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light'
}

async function loadMermaid(): Promise<MermaidApi> {
  if (!loader) loader = import('mermaid').then((module) => module.default)
  return loader
}

function themeVariables(theme: 'light' | 'dark'): Record<string, string | boolean> {
  const styles = getComputedStyle(document.documentElement)
  const read = (name: string, fallback: string): string => (
    styles.getPropertyValue(name).trim() || fallback
  )
  const ink = read('--ink', '#4c5549')
  const emerald = read('--emerald', '#397157')
  const variables: Record<string, string | boolean> = {
    darkMode: theme === 'dark',
    background: read('--card', '#fffdf8'),
    primaryColor: read('--mint', '#d2ddd6'),
    primaryTextColor: ink,
    primaryBorderColor: emerald,
    secondaryColor: read('--paper-deep', '#f4f2e8'),
    tertiaryColor: read('--mint-deep', '#c9e4d4'),
    lineColor: read('--muted', '#65735f'),
    textColor: ink,
    mainBkg: read('--mint', '#d2ddd6'),
    nodeBorder: emerald,
    clusterBkg: read('--paper-deep', '#f4f2e8'),
    clusterBorder: read('--border', '#dedfd4'),
    edgeLabelBackground: read('--card', '#fffdf8'),
    titleColor: ink,
    nodeTextColor: ink,
    fontSize: '12px',
    fontFamily: getComputedStyle(document.body).fontFamily,
    actorBkg: read('--card', '#fffdf8'),
    actorBorder: emerald,
    actorTextColor: ink,
    signalColor: read('--muted', '#65735f'),
    signalTextColor: ink,
    labelBoxBkgColor: read('--paper-deep', '#f4f2e8'),
    labelBoxBorderColor: read('--border', '#dedfd4'),
    labelTextColor: ink,
    loopTextColor: ink,
    noteBkgColor: read('--mint', '#d2ddd6'),
    noteBorderColor: emerald,
    noteTextColor: ink,
    activationBkgColor: read('--mint', '#d2ddd6'),
    activationBorderColor: emerald,
    sectionBkgColor: read('--paper-deep', '#f4f2e8'),
    altSectionBkgColor: read('--card', '#fffdf8'),
    taskBkgColor: read('--mint', '#d2ddd6'),
    taskBorderColor: emerald,
    taskTextColor: ink,
    taskTextDarkColor: ink,
    gridColor: read('--border', '#dedfd4'),
    todayLineColor: emerald,
    dropShadow: 'none',
    nodeShadow: false,
    // 数据类图表必须用可区分的颜色，不能全部从主题绿色派生。
    // 这些浅色底配深色百分比标签，浅色/深色主题下都保持可读。
    pieSectionTextColor: '#26302a',
    pieLegendTextColor: ink,
    pieTitleTextColor: ink,
    pieStrokeColor: read('--card', '#fffdf8'),
    pieOuterStrokeColor: read('--muted', '#65735f'),
    pieStrokeWidth: '1px',
    pieOuterStrokeWidth: '1px',
    pieOpacity: '1',
  }
  const categorical = [
    '#8dd3c7', '#ffffb3', '#bebada', '#fb8072',
    '#80b1d3', '#fdb462', '#b3de69', '#fccde5',
    '#d9d9d9', '#f781bf', '#ccebc5', '#ffed6f',
  ]
  categorical.forEach((color, index) => {
    // pie 与 timeline 的 cScale 都按索引取色，统一交给同一组类别色。
    variables[`pie${index + 1}`] = color
    variables[`cScale${index}`] = color
  })
  categorical.slice(0, 8).forEach((color, index) => {
    variables[`git${index}`] = color
    variables[`venn${index + 1}`] = color
  })
  return variables
}

async function renderNow(source: string): Promise<string> {
  const theme = currentTheme()
  const mermaid = await loadMermaid()
  if (theme !== configuredTheme) {
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: 'strict',
      theme: 'base',
      themeVariables: themeVariables(theme),
    })
    configuredTheme = theme
  }
  await mermaid.parse(source)
  const result = await mermaid.render(`mermaid-svg-${renderCounter += 1}`, source)
  return result.svg
}

/** Render one Mermaid diagram; calls are serialized to avoid Mermaid ID races. */
export function renderMermaidSvg(source: string): Promise<string> {
  const task = queue.then(() => renderNow(source))
  queue = task.then(() => undefined, () => undefined)
  return task
}
