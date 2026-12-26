import { computed, onMounted, onUnmounted, ref } from 'vue';

const CELEBRATION_MS = 5000;

/**
 * A per-folder goal for how many ratings to do. The server counts the votes
 * (state.voteCount, which leaves out imported ones), so 409s, cancels, and
 * other tabs can't throw the count off; localStorage only remembers the target,
 * the count the goal started from, and whether it has been celebrated.
 *
 * The display window decides nothing itself: it shows what the controller
 * sends, through receiveGoal().
 *
 * @param {object} deps
 * @param {{id: number}} deps.folder
 * @param {object} deps.state - the reactive comparison state
 * @param {boolean} deps.isDisplayWindow
 * @param {(celebrate: boolean) => void} deps.broadcastGoal
 */
export function useRatingGoal({ folder, state, isDisplayWindow, broadcastGoal }) {
    const STORAGE_KEY = `image-sorter-goal-${folder.id}`;

    // { target, baseline, reached }, or null when no goal is set.
    const saved = ref(null);
    // Display-window-only: the controller's latest { target, done, reached }.
    const received = ref(null);
    // The target being congratulated on, while the banner is showing.
    const celebratedTarget = ref(null);
    let celebrationTimeout = null;

    const goal = computed(() => {
        if (isDisplayWindow) {
            return received.value;
        }

        return saved.value && {
            target: saved.value.target,
            done: Math.max(0, state.voteCount - saved.value.baseline),
            reached: saved.value.reached,
        };
    });

    function load() {
        let stored;

        try {
            stored = localStorage.getItem(STORAGE_KEY);
        } catch {
            return; // Storage disabled: the goal lives in this page only.
        }

        try {
            const value = JSON.parse(stored);
            const isValid = value?.target > 0 && Number.isInteger(value.target) && Number.isInteger(value.baseline);
            saved.value = isValid
                ? { target: value.target, baseline: value.baseline, reached: value.reached === true }
                : null;
        } catch {
            saved.value = null;
        }
    }

    function save(value) {
        saved.value = value;

        try {
            if (value) {
                localStorage.setItem(STORAGE_KEY, JSON.stringify(value));
            } else {
                localStorage.removeItem(STORAGE_KEY);
            }
        } catch {
            // Storage disabled or full — see load().
        }
    }

    function celebrate(target) {
        clearTimeout(celebrationTimeout);
        celebratedTarget.value = target;
        celebrationTimeout = setTimeout(() => {
            celebratedTarget.value = null;
        }, CELEBRATION_MS);
    }

    // `reached` is saved before celebrating and never unset, so cancelling and
    // voting again, or refreshing, doesn't congratulate twice for one goal.
    function checkReached() {
        const isNewlyReached = goal.value !== null && !goal.value.reached && goal.value.done >= goal.value.target;

        if (isNewlyReached) {
            save({ ...saved.value, reached: true });
            celebrate(saved.value.target);
        }

        broadcastGoal(isNewlyReached);
    }

    function startGoal(target) {
        save({ target, baseline: state.voteCount, reached: false });
        broadcastGoal(false);
    }

    function changeTarget(target) {
        save({ ...saved.value, target });
        checkReached();
    }

    function clearGoal() {
        save(null);
        broadcastGoal(false);
    }

    // Call after a fresh server state has been applied. Reads storage again
    // first, in case another tab has already changed or celebrated this goal.
    function updateGoal() {
        load();

        // Cancelling votes older than the goal must not leave it in debt.
        if (saved.value && state.voteCount < saved.value.baseline) {
            save({ ...saved.value, baseline: state.voteCount });
        }

        checkReached();
    }

    function receiveGoal(message) {
        received.value = message.goal;

        if (message.celebrate) {
            celebrate(message.goal.target);
        }
    }

    // Another tab changed the goal. It has already told the display window,
    // with a fresher vote count than this tab's.
    function handleStorage(event) {
        if (event.key === STORAGE_KEY || event.key === null) {
            load();
        }
    }

    if (!isDisplayWindow) {
        load();
    }

    onMounted(() => {
        if (!isDisplayWindow) {
            window.addEventListener('storage', handleStorage);
            // The page may have closed before the last vote's response arrived.
            // The baseline is left alone here: a page restored from the
            // browser's cache can carry an outdated, lower vote count.
            checkReached();
        }
    });
    onUnmounted(() => {
        window.removeEventListener('storage', handleStorage);
        clearTimeout(celebrationTimeout);
    });

    return {
        goal,
        celebratedTarget,
        startGoal,
        changeTarget,
        clearGoal,
        updateGoal,
        receiveGoal,
    };
}
