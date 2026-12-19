// Electron fixture: hold the first navigation while the real sidecar starts.
const { app } = require('electron')
const path = require('node:path')
app.once('browser-window-created', (_, window) => {
  const navigate = window.loadURL.bind(window)
  let first = true
  let pending = false
  window.loadURL = async (url, ...args) => {
    if (pending) throw new Error('overlapping startup navigations')
    if (!first) return navigate(url, ...args)
    first = false
    pending = true
    try {
      await new Promise(resolve => setTimeout(resolve, 1500))
      return await navigate(url, ...args)
    } finally {
      pending = false
    }
  }
})
require(path.resolve('desktop/main.js'))
