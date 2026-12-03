<script lang="ts">
import { computed, defineComponent, h } from 'vue'
import { renderMarkdownNodes } from '../lib/markdown'

export default defineComponent({
  name: 'MarkdownContent',
  inheritAttrs: false,
  props: {
    source: { type: String, default: '' },
  },
  setup(props, { attrs }) {
    const nodes = computed(() => renderMarkdownNodes(props.source))
    return () => h(
      'div',
      { ...attrs, class: ['prose', attrs.class] },
      nodes.value,
    )
  },
})
</script>
