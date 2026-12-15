// 首屏同步恢复深浅色主题，消除 WebView 挂载前闪烁/偶发黑屏
;(function () {
  try {
    var stored = localStorage.getItem('myphoto-theme')
    var isDark =
      stored === 'dark' ||
      ((!stored || stored === 'auto') &&
        window.matchMedia &&
        window.matchMedia('(prefers-color-scheme: dark)').matches)
    if (isDark) {
      document.documentElement.classList.add('dark')
    } else {
      document.documentElement.classList.remove('dark')
    }
  } catch (_) {}
})()
