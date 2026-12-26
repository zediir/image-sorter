import { onMounted, onUnmounted, ref, watch } from 'vue';

/**
 * Dual-monitor mode: lets a two-monitor setup show file1 in one window (the
 * "controller", which does all the voting) and file2 in another (the
 * "display window", opened via openDisplayWindow() with ?monitor=2), synced
 * live over the browser's BroadcastChannel API — same-origin, same-browser
 * only, no server/websocket component, since both windows are always the
 * same local machine.
 *
 * @param {object} deps
 * @param {{id: number}} deps.folder
 * @param {object} deps.state - the reactive comparison state (read here, and
 *   overwritten wholesale on the display window when a 'state' message arrives)
 * @param {(isGreater: boolean) => void} deps.choose - casts a vote as the controller
 * @param {(entering: boolean) => Promise<void>} deps.setFullscreen
 * @param {(url: string) => void} deps.onImageLoaded - controller-side: file2's cross-window load confirmation
 * @param {() => void} deps.onControllerEnterFullscreen
 * @param {() => void} [deps.onExit] - called when exitDualMode() runs, so the
 *   caller can reset anything of its own (e.g. its fullscreen overlay)
 * @param {() => object|null} deps.currentGoal - controller-side: the rating
 *   goal as the display window should show it
 * @param {(message: {goal: object|null, celebrate: boolean}) => void} deps.onGoal -
 *   display-side: the controller sent its rating goal
 */
export function useDualMonitor({
    folder,
    state,
    choose,
    setFullscreen,
    onImageLoaded,
    onControllerEnterFullscreen,
    onExit,
    currentGoal,
    onGoal,
}) {
    const isDisplayWindow = new URLSearchParams(window.location.search).get('monitor') === '2';

    // Controller-side only: whether the single-file1-card dual-monitor layout
    // is currently showing. Distinct from displayWindowConnected below:
    // exiting dual mode (the user's "Exit dual-monitor mode" link) turns this
    // off without implying the display window itself closed, so the
    // controller can offer to simply resume rather than only ever "open a
    // new" display window.
    const dualModeActive = ref(false);
    // Controller-side only: true once some display window has announced
    // itself and hasn't since told us it closed (see the 'display-closed'
    // message below, sent from the display window's own beforeunload
    // handler) — lets the "back to dual mode" button resume the existing
    // window instead of calling window.open() again, which would needlessly
    // refocus/reload it.
    const displayWindowConnected = ref(false);
    // Display-window-only: whether this window's own <img> (always file2)
    // has finished loading.
    const displayImageReady = ref(false);

    const channel = typeof BroadcastChannel !== 'undefined'
        ? new BroadcastChannel(`image-sorter-folder-${folder.id}`)
        : null;

    // Persists dualModeActive/displayWindowConnected across a page refresh of
    // the controller — sessionStorage specifically (not localStorage), since
    // it should survive a reload of this tab but not linger into some
    // unrelated later browsing session where the display window is
    // definitely gone.
    const DUAL_MODE_STORAGE_KEY = `image-sorter-dual-mode-${folder.id}`;
    let pingTimeout = null;

    function loadDualModeState() {
        try {
            return JSON.parse(sessionStorage.getItem(DUAL_MODE_STORAGE_KEY));
        } catch {
            return null;
        }
    }

    function saveDualModeState() {
        try {
            sessionStorage.setItem(DUAL_MODE_STORAGE_KEY, JSON.stringify({
                connected: displayWindowConnected.value,
                active: dualModeActive.value,
            }));
        } catch {
            // Private browsing / storage disabled — resuming after a refresh
            // just won't work, which is no worse than before this existed.
        }
    }

    if (!isDisplayWindow) {
        watch([dualModeActive, displayWindowConnected], saveDualModeState);
    }

    // Reset whenever the underlying file2 changes, same as the controller's
    // own file2Loaded — a fresh pair always has to prove itself again.
    watch(() => state.file2Url, () => {
        displayImageReady.value = false;
    });

    // Controller-side only — tells any attached display window what to show
    // next. Cheap to always send, and it's the only way a display window
    // (which may attach after the fact) finds out about a vote.
    function broadcastState() {
        channel?.postMessage({
            type: 'state',
            file1: state.file1,
            file2: state.file2,
            file1Url: state.file1Url,
            file2Url: state.file2Url,
            exitSorting: state.exitSorting,
        });
    }

    // Controller-side only — separate from 'state', whose fields the display
    // window copies wholesale into its own state. `celebrate` is true only for
    // the one message sent as the goal is reached, so a display window that
    // opens or refreshes afterwards doesn't replay the banner.
    function broadcastGoal(celebrate = false) {
        channel?.postMessage({ type: 'goal', goal: currentGoal(), celebrate });
    }

    // Display-window-only: fires when this window's own file2 <img> finishes
    // loading (or fails to) — tells the controller so it can unblock voting.
    function handleDisplayImageLoad() {
        displayImageReady.value = true;
        channel?.postMessage({ type: 'image-loaded', url: state.file2Url });
    }

    function handleChannelMessage({ data: msg }) {
        if (isDisplayWindow) {
            if (msg.type === 'state') {
                Object.assign(state, msg);
            } else if (msg.type === 'goal') {
                onGoal(msg);
            } else if (msg.type === 'ping') {
                // The controller just reloaded and is checking whether the
                // dual mode it remembers from sessionStorage is still
                // actually backed by a live display window — reply so it
                // doesn't time out and fall back to "Open second-monitor
                // display".
                channel?.postMessage({ type: 'pong' });
            } else if (msg.type === 'fullscreen') {
                setFullscreen(msg.entering);
            }
            return;
        }

        // Controller: a display window either just mounted and wants the
        // current pair (it has its own possibly-stale copy from its own page
        // load), is relaying a keypress since it has no way to vote on its
        // own, is telling us it's closing (see the display-side beforeunload
        // handler), or is answering our own liveness ping after a
        // controller-side page refresh.
        if (msg.type === 'request-state') {
            clearTimeout(pingTimeout);
            dualModeActive.value = true;
            displayWindowConnected.value = true;
            broadcastState();
            broadcastGoal();
        } else if (msg.type === 'choose') {
            clearTimeout(pingTimeout);
            dualModeActive.value = true;
            displayWindowConnected.value = true;
            choose(msg.isGreater);
        } else if (msg.type === 'image-loaded') {
            onImageLoaded(msg.url);
        } else if (msg.type === 'display-closed') {
            clearTimeout(pingTimeout);
            dualModeActive.value = false;
            displayWindowConnected.value = false;
        } else if (msg.type === 'pong') {
            // Confirms whatever dualModeActive we optimistically restored
            // from sessionStorage — deliberately does NOT force
            // dualModeActive to true itself, unlike request-state/choose
            // above: if the user had exited dual mode before refreshing, a
            // live display window shouldn't un-exit it out from under them.
            clearTimeout(pingTimeout);
            displayWindowConnected.value = true;
            broadcastState();
            broadcastGoal();
        } else if (msg.type === 'fullscreen') {
            setFullscreen(msg.entering);
            if (msg.entering) {
                onControllerEnterFullscreen();
            }
        }
    }

    function openDisplayWindow() {
        const url = new URL(window.location.href);
        url.searchParams.set('monitor', '2');
        // A fixed window name means clicking this again focuses the same
        // window instead of spawning duplicates.
        window.open(url.toString(), `image-sorter-display-${folder.id}`, 'noopener');
        dualModeActive.value = true;
        displayWindowConnected.value = true;
    }

    // Re-enters the single-file1-card layout without touching the display
    // window at all — used once it's already connected, so "back to dual
    // mode" doesn't needlessly refocus/reload that window via window.open()
    // again.
    function resumeDualMode() {
        dualModeActive.value = true;
    }

    function exitDualMode() {
        dualModeActive.value = false;
        onExit?.();
    }

    // The display window has no state of its own to vote against (and no
    // axios call to make) — it just relays the keypress to the controller
    // over the channel, which votes and broadcasts the result back to both
    // windows.
    function voteOrBroadcast(isGreater) {
        if (isDisplayWindow) {
            channel?.postMessage({ type: 'choose', isGreater });
        } else {
            choose(isGreater);
        }
    }

    // Display-window-only: this app has no client router, so closing the tab
    // or navigating away never runs Vue's onUnmounted — beforeunload is the
    // only reliable "I'm going away" signal, and it's what lets the
    // controller know to stop offering "resume dual mode" and fall back to
    // "open a new" window.
    function notifyDisplayClosing() {
        channel?.postMessage({ type: 'display-closed' });
    }

    onMounted(() => {
        channel?.addEventListener('message', handleChannelMessage);

        if (isDisplayWindow) {
            // Ask the controller for the authoritative current pair — this
            // window's own initial state came from its own page load, which
            // may already be stale if the controller voted since then.
            channel?.postMessage({ type: 'request-state' });
            window.addEventListener('beforeunload', notifyDisplayClosing);
        } else {
            // A page refresh loses all in-memory state, but sessionStorage
            // remembers whether a display window was connected — restore
            // that optimistically, then ping it to make sure it's actually
            // still there (it may well have been closed while this tab was
            // reloading) before fully trusting it.
            const saved = loadDualModeState();
            if (saved?.connected) {
                displayWindowConnected.value = true;
                dualModeActive.value = saved.active === true;
                channel?.postMessage({ type: 'ping' });
                pingTimeout = setTimeout(() => {
                    displayWindowConnected.value = false;
                    dualModeActive.value = false;
                }, 1500);
            }
        }
    });

    onUnmounted(() => {
        channel?.close();
        clearTimeout(pingTimeout);
        if (isDisplayWindow) {
            window.removeEventListener('beforeunload', notifyDisplayClosing);
        }
    });

    return {
        isDisplayWindow,
        dualModeActive,
        displayWindowConnected,
        displayImageReady,
        channel,
        broadcastState,
        broadcastGoal,
        handleDisplayImageLoad,
        openDisplayWindow,
        resumeDualMode,
        exitDualMode,
        voteOrBroadcast,
    };
}
