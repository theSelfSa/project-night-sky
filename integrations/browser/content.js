// Project Night Sky: video commands from the dial for this frame's main video.
;(() => {
  const api = globalThis.browser ?? globalThis.chrome
  const youtube = /(^|\.)youtube\.com$/.test(location.hostname)
  const netflix = /(^|\.)netflix\.com$/.test(location.hostname)

  // The video worth controlling: playing first, then the largest on screen.
  function main() {
    let best = null
    let score = 0
    for (const v of document.querySelectorAll('video')) {
      const r = v.getBoundingClientRect()
      const area = Math.max(0, r.width) * Math.max(0, r.height)
      if (!area || !(v.duration > 0)) continue
      const s = area * (v.paused ? 1 : 4)
      if (s > score) {
        score = s
        best = v
      }
    }
    return best
  }

  // Tell the bridge whether this frame has a video, so commands reach it.
  let last = ''
  function announce() {
    const v = main()
    const r = v?.getBoundingClientRect()
    const message = { type: 'videos', area: r ? Math.round(r.width * r.height) : 0, playing: !!v && !v.paused }
    const key = JSON.stringify(message)
    if (key === last) return
    last = key
    api.runtime.sendMessage(message).catch(() => {})
  }
  for (const e of ['play', 'pause', 'loadedmetadata', 'emptied', 'ended']) document.addEventListener(e, announce, true)
  announce()

  const clock = (s) => {
    s = Math.max(0, Math.round(s))
    const h = Math.floor(s / 3600)
    const m = Math.floor((s % 3600) / 60)
    const sec = String(s % 60).padStart(2, '0')
    return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`
  }

  // Chapter starts, in seconds: YouTube's chapter list, else timestamps in the description.
  function chapters() {
    const parse = (t) => t.trim().split(':').reduce((a, n) => a * 60 + Number(n), 0)
    let times = [...document.querySelectorAll('ytd-macro-markers-list-item-renderer #time')].map((e) => parse(e.textContent ?? ''))
    if (!times.length) {
      times = [...document.querySelectorAll('#description a[href*="t="]')]
        .map((a) => Number(new URL(a.href, location.href).searchParams.get('t')?.replace('s', '')))
    }
    return [...new Set(times.filter((t) => Number.isFinite(t)))].sort((a, b) => a - b)
  }

  function seek(v, by) {
    if (netflix) {
      window.postMessage({ nightsky: 'netflix-seek', by }, location.origin)
      return `${by > 0 ? '+' : ''}${by} s`
    }
    v.currentTime = Math.min(Math.max(0, v.currentTime + by), v.duration || Infinity)
    return clock(v.currentTime)
  }

  const commands = {
    seek: (v, value) => seek(v, value || 5),
    speed: (v, value) => {
      const rate = Math.round(Math.min(4, Math.max(0.25, v.playbackRate + (value || 0.25))) * 100) / 100
      v.playbackRate = rate
      return `${rate}×`
    },
    chapter: (v, value) => {
      const list = chapters()
      if (!list.length) return 'No chapters'
      const now = v.currentTime
      const target = value > 0 ? list.find((t) => t > now + 1) : [...list].reverse().find((t) => t < now - 3) ?? 0
      if (target === undefined) return 'Last chapter'
      v.currentTime = target
      return `Chapter ${list.indexOf(target) + 1 || 1} · ${clock(target)}`
    },
    play_pause: (v) => {
      if (v.paused) v.play()
      else v.pause()
      return v.paused ? 'Paused' : 'Playing'
    },
    captions: (v) => {
      const button = youtube && document.querySelector('.ytp-subtitles-button')
      if (button) {
        button.click()
        return button.getAttribute('aria-pressed') === 'true' ? 'Captions on' : 'Captions off'
      }
      const tracks = [...v.textTracks].filter((t) => t.kind === 'subtitles' || t.kind === 'captions')
      if (!tracks.length) return 'No captions'
      const on = tracks.some((t) => t.mode === 'showing')
      tracks.forEach((t, i) => (t.mode = !on && i === 0 ? 'showing' : 'disabled'))
      return on ? 'Captions off' : 'Captions on'
    },
    restart: (v) => {
      v.currentTime = 0
      return 'From the start'
    },
    // YouTube's own Skip button, when it shows one.
    skip_ad: () => {
      const button = document.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern')
      if (!button) return document.querySelector('#movie_player.ad-showing') ? 'No Skip button yet' : 'No ad'
      button.click()
      return 'Ad skipped'
    },
    // The next or previous Short, by the page's own buttons.
    shorts: (_v, value) => {
      const button = document.querySelector(value < 0 ? '#navigation-button-up button' : '#navigation-button-down button')
      if (!button) return 'Not on Shorts'
      button.click()
      return value < 0 ? 'Previous Short' : 'Next Short'
    },
  }

  // YouTube's state, for the dial's wheels: which views are on (theater,
  // mini player, captions), an ad, Shorts, a live stream and the speed. Only
  // the page itself, when it changes, and only these words.
  if (youtube && window === window.top) {
    let sent = ''
    let soon = null
    const state = () => {
      const player = document.querySelector('#movie_player')
      const v = main()
      const views = []
      if (document.querySelector('ytd-watch-flexy[theater]')) views.push('theater')
      if (document.querySelector('ytd-app[miniplayer-is-active]')) views.push('mini')
      if (document.querySelector('#movie_player .ytp-subtitles-button[aria-pressed="true"]')) views.push('captions')
      if (player?.classList.contains('ad-showing')) views.push('ad')
      if (location.pathname.startsWith('/shorts/')) views.push('shorts')
      const live = !!player?.classList.contains('ytp-live') || v?.duration === Infinity
      return { views, live, speed: v ? v.playbackRate : 1 }
    }
    const tell = () => {
      soon = null
      const s = state()
      const key = JSON.stringify(s)
      if (key === sent) return
      sent = key
      api.runtime.sendMessage({ type: 'page', state: s }).catch(() => {})
    }
    // YouTube changes its classes often: one look a quarter second after a burst.
    const later = () => {
      soon ??= setTimeout(tell, 250)
    }
    new MutationObserver(later).observe(document.documentElement, { subtree: true, attributes: true, attributeFilter: ['class', 'theater', 'aria-pressed', 'miniplayer-is-active'] })
    for (const e of ['ratechange', 'loadedmetadata', 'play', 'pause']) document.addEventListener(e, later, true)
    window.addEventListener('yt-navigate-finish', later)
    tell()
  }

  api.runtime.onMessage.addListener((message, _sender, reply) => {
    if (message?.type !== 'command') return
    const v = main()
    const run = commands[message.command]
    if (message.command === 'skip_ad' || message.command === 'shorts') return reply({ notice: run(v, Number(message.value) || 0) })
    if (!v) return reply({ notice: 'No video on this page' })
    if (!run) return reply({ notice: `Unknown video command: ${message.command}` })
    reply({ notice: run(v, Number(message.value) || 0) })
  })
})()
