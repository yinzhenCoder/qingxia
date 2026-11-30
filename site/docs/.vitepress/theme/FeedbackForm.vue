<script setup>
import { ref } from 'vue'

const title = ref('')
const details = ref('')
const busy = ref(false)
const result = ref('')
const failed = ref(false)

async function submit() {
  if (busy.value) return
  busy.value = true
  result.value = ''
  failed.value = false
  try {
    const response = await fetch('/api/feedback', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ title: title.value, details: details.value })
    })
    const data = await response.json()
    if (!response.ok) throw new Error(data.error || '暂时无法提交，请稍后再试。')
    result.value = `留言 #${data.id} 已收到，谢谢你的建议。`
    title.value = ''
    details.value = ''
  } catch (error) {
    failed.value = true
    result.value = error instanceof TypeError || error instanceof SyntaxError
      ? '连接留言服务失败，请检查网络后重试。'
      : error.message
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <form class="request-form" @submit.prevent="submit">
    <label for="tool-name">工具名称或一句话描述</label>
    <input id="tool-name" v-model="title" type="text" required maxlength="80" placeholder="例如，批量计算文件哈希">
    <label for="tool-details">使用场景</label>
    <textarea id="tool-details" v-model="details" required maxlength="2000" rows="5" placeholder="你会在什么情况下用它？需要哪些输入和输出？"></textarea>
    <small>请使用示例描述，避免填写真实身份信息、密钥等敏感数据。</small>
    <button class="primary" :disabled="busy" type="submit">{{ busy ? '正在提交…' : '提交留言' }}</button>
    <p role="status" aria-live="polite" :class="{ 'feedback-error': failed }">{{ result }}</p>
  </form>
</template>
