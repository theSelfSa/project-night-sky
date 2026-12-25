// Netflix stops playback when a page changes the video's time directly; its
// own player seeks safely. Runs in the page, asked by content.js.
window.addEventListener('message', (e) => {
  if (e.source !== window || e.data?.nightsky !== 'netflix-seek') return
  try {
    const player = window.netflix.appContext.state.playerApp.getAPI().videoPlayer
    const session = player.getVideoPlayerBySessionId(player.getAllPlayerSessionIds()[0])
    session.seek(Math.max(0, session.getCurrentTime() + e.data.by * 1000))
  } catch {
    // Player not ready.
  }
})
