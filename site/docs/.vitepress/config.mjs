import { defineConfig } from 'vitepress'
import { copyFileSync, mkdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const publicDir = fileURLToPath(new URL('../public/', import.meta.url))
mkdirSync(publicDir, { recursive: true })
copyFileSync(fileURLToPath(new URL('../../../assets/qingxia.ico', import.meta.url)), publicDir + '/qingxia.ico')

export default defineConfig({
  lang: 'zh-CN',
  title: '轻匣',
  description: 'Windows 原生离线工具箱。JSON 美化、时间戳转换、UUID 和测试号码生成。',
  cleanUrls: true,
  appearance: false,
  head: [
    ['link', { rel: 'icon', href: '/qingxia.ico' }],
    ['meta', { name: 'theme-color', content: '#136455' }],
    ['script', {
      defer: '',
      src: 'https://analytics.msfpswlai.cn/script.js',
      'data-website-id': '2c3d67e4-3bdb-4a5e-8fe7-93aea35ba1a8'
    }]
  ],
  themeConfig: {
    logo: '/qingxia.ico',
    nav: [
      { text: '使用指南', link: '/guide' },
      { text: '工具留言', link: '/feedback' },
      { text: 'GitHub', link: 'https://github.com/yinzhenCoder/qingxia' }
    ],
    outline: { label: '本页目录', level: 2 },
    returnToTopLabel: '回到顶部',
    darkModeSwitchLabel: '外观',
    sidebarMenuLabel: '菜单'
  }
})
