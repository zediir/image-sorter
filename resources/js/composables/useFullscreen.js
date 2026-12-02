import { onMounted, onUnmounted, ref } from 'vue';

/**
 * Wraps the browser's real Fullscreen API (element.requestFullscreen() /
 * document.exitFullscreen()) — not F11, which is the browser's own
 * window-chrome fullscreen and never goes through this API at all: no
 * fullscreenchange event fires and document.fullscreenElement never changes,
 * so a page has no way to detect or trigger it. requestFullscreen()/
 * exitFullscreen() look the same to the user (hide the tab/address bar in
 * Chrome) but are something a page's own JS can control and observe, which is
 * why SortApp.vue's "f" shortcut uses this instead of relying on F11.
 */
export function useFullscreen() {
    // Mirrors document.fullscreenElement, kept in sync via the
    // fullscreenchange listener below — reacts to any change to the real
    // fullscreen state, not just our own setFullscreen() calls, but also
    // e.g. the browser's native Escape-exits-fullscreen behavior.
    const isFullscreen = ref(false);

    function handleFullscreenChange() {
        isFullscreen.value = !!document.fullscreenElement;
    }

    // Applies an explicit target state rather than blindly toggling, and is
    // a no-op if this window is already in that state — that idempotency
    // matters for the remote side of a dual-monitor fullscreen broadcast: if
    // window A is already fullscreen and window B then broadcasts its own
    // "entering" after a fresh user press, a blind toggle on A would exit it
    // instead of leaving an already-matching window untouched.
    async function setFullscreen(entering) {
        try {
            if (entering) {
                if (!document.fullscreenElement && typeof document.documentElement.requestFullscreen === 'function') {
                    await document.documentElement.requestFullscreen();
                }
            } else if (document.fullscreenElement) {
                await document.exitFullscreen();
            }
        } catch {
            // No direct user gesture, denied by policy, or unsupported —
            // falling back to the existing layout (fullscreen or not) is a
            // fine outcome.
        }
    }

    function toggleFullscreen() {
        return setFullscreen(!document.fullscreenElement);
    }

    onMounted(() => document.addEventListener('fullscreenchange', handleFullscreenChange));
    onUnmounted(() => document.removeEventListener('fullscreenchange', handleFullscreenChange));

    return { isFullscreen, setFullscreen, toggleFullscreen };
}
