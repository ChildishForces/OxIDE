/**
 * Recordings that don't flash as they load. A `.film` (global.css) is a
 * still with its video over it, unseen until it has a frame on the screen:
 * a video on its own goes blank between being told to play and its first
 * frame (Safari drops its `poster` at once), and swaps the still for it in
 * one step.
 */

/**
 * Fades `video` in over its still (`data-drawn`) once its first frame has been
 * drawn. Returns what stops waiting for it.
 */
export function showWhenDrawn(video: HTMLVideoElement): () => void {
  if (video.dataset.drawn !== undefined) return () => {};
  const show = () => {
    video.dataset.drawn = '';
  };
  if ('requestVideoFrameCallback' in video) {
    const waiting = video.requestVideoFrameCallback(show);
    return () => video.cancelVideoFrameCallback(waiting);
  }
  // An older browser: once its time has moved, it has drawn one.
  const el: HTMLVideoElement = video;
  const moved = () => {
    if (el.currentTime === 0) return;
    el.removeEventListener('timeupdate', moved);
    show();
  };
  el.addEventListener('timeupdate', moved);
  return () => el.removeEventListener('timeupdate', moved);
}
