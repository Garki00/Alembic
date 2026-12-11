import { defineStore } from 'pinia'
import { loadAutomation, loadAutomations, type AutomationDetail, type AutomationTask } from '../api/automations'
import { errorMessage } from '../api/client'

export const useAutomationsStore = defineStore('automations', {
  state: () => ({
    tasks: [] as AutomationTask[],
    detail: null as AutomationDetail | null,
    selectedId: '',
    groupBy: 'status' as 'status' | 'workspace' | 'all',
    editor: null as { task?: AutomationTask } | null,
    refreshing: false,
    listLoaded: false,
    error: '',
  }),

  actions: {
    async select(id: string) {
      this.selectedId = id
      this.detail = null
      if (!id) return
      try {
        const detail = await loadAutomation(id)
        if (this.selectedId === id) this.detail = detail
      } catch (error) {
        if (this.selectedId === id) this.error = errorMessage(error)
      }
    },

    async refresh() {
      if (this.refreshing) return
      this.refreshing = true
      const selectedAtRequest = this.selectedId
      try {
        this.tasks = (await loadAutomations()).tasks
        // 后台轮询只更新数据，已加载的空列表不应重新进入初次加载状态。
        this.listLoaded = true
        // 列表请求发出后可能刚保存或切换了任务，旧快照不能覆盖新选择。
        if (this.selectedId === selectedAtRequest && !this.tasks.some((task) => task.id === this.selectedId)) {
          this.selectedId = this.tasks[0]?.id || ''
          this.detail = null
        }
        const id = this.selectedId
        if (id) {
          const detail = await loadAutomation(id)
          if (this.selectedId === id) this.detail = detail
        }
        this.error = ''
      } catch (error) {
        this.error = errorMessage(error)
      } finally {
        this.refreshing = false
      }
    },
  },
})
