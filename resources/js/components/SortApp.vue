<script setup>
import { computed, onMounted, onUnmounted, reactive, ref, watch } from 'vue';
import axios from 'axios';
import ImageCompareCard from './ImageCompareCard.vue';
import GoalControl from './GoalControl.vue';
import GoalOverlay from './GoalOverlay.vue';
import OrderImport from './OrderImport.vue';
import RankingSlideshow from './RankingSlideshow.vue';
import { useFullscreen } from '../composables/useFullscreen';
import { useDualMonitor } from '../composables/useDualMonitor';
import { useComparisonPreview } from '../composables/useComparisonPreview';
import { useRatingGoal } from '../composables/useRatingGoal';

const props = defineProps({
    initialState: { type: Object, required: true },
    folder: { type: Object, required: true },
});

const state = reactive({ ...props.initialState });
const loading = ref(false);
const error = ref(null);

// Guards against casting a vote while either side of the pending pair hasn't
// actually finished loading yet — in single-window mode both flags come from
// the two ImageCompareCards' own 'loaded' events; in dual-monitor mode
// file2Loaded instead comes from the display window confirming (over the
// channel) that *it* has finished loading file2, since the controller never
// renders file2 itself in that mode. Reset to false below whenever the
// underlying URL changes, so a fresh pair always has to prove itself again.
const file1Loaded = ref(false);
const file2Loaded = ref(false);
const refinementFile1Loaded = ref(false);
const refinementFile2Loaded = ref(false);

// Once SortService has nothing left to ask (state.exitSorting is false), lets
// the user keep voting on the backend's suggested closest-Elo-rating pair
// (state.refinementFile1/2) to sharpen the Elo ranking further — see
// EloRatingService::nextRefinementPair() for how that pair is chosen. Off by
// default so "Sorting done" still reads as done unless the user opts in.
const refiningRatings = ref(false);

// Controller-side only: fullscreening file1 while in dual-monitor mode. This
// is deliberately its own bare overlay rather than reusing the comparison
// preview (RankingSlideshow) — that preview pairs file1 *and* file2 together
// and can swap which one shows in slot 0 (see useComparisonPreview's
// notifyVoteApplied(), for why), which is exactly wrong here: the whole point
// of dual-monitor mode is file1 always on this monitor, file2 always on the
// other, so this always shows state.file1Url directly, matching the display
// window's own plain rendering of state.file2Url.
const controllerFullscreen = ref(false);

const { isFullscreen, setFullscreen, toggleFullscreen } = useFullscreen();

const {
    rankingMode,
    rankingNames,
    slideshowImages,
    slideshowOpen,
    slideshowStartIndex,
    placedFilenames,
    previewIndex,
    previewImages,
    previewGeneration,
    openPreview,
    closePreview,
    openSlideshow,
    closeSlideshow,
    captureChosenFilename,
    chooseFromPreview,
    notifyVoteApplied,
} = useComparisonPreview({ state, choose });

const {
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
} = useDualMonitor({
    folder: props.folder,
    state,
    choose,
    setFullscreen,
    onImageLoaded: (url) => {
        if (url === state.file2Url) {
            file2Loaded.value = true;
        }
    },
    onControllerEnterFullscreen: () => {
        controllerFullscreen.value = true;
    },
    onExit: () => {
        controllerFullscreen.value = false;
    },
    currentGoal: () => goal.value,
    onGoal: (message) => receiveGoal(message),
});

const {
    goal,
    celebratedTarget,
    startGoal,
    changeTarget,
    clearGoal,
    updateGoal,
    receiveGoal,
} = useRatingGoal({ folder: props.folder, state, isDisplayWindow, broadcastGoal });

// Toggles fullscreen on this window and, if it's the controller *entering*
// fullscreen, also switches to the big single-image view (pointless to be
// fullscreen around the small compact card, header, and ranking list) —
// exiting deliberately leaves that view as-is; Escape or clicking it (now
// that it's no longer genuinely fullscreen) still shrinks it back down.
// Also asks the other window (over the channel) to adopt the same resulting
// state — a best-effort nudge, since the Fullscreen API requires a direct
// user gesture in the specific window it's called from, so only the window
// the key was actually pressed in is guaranteed to succeed at *entering*
// fullscreen (exiting has no such restriction and should always work). The
// broadcast carries `entering` (this window's own before/after) rather than
// just "toggle", precisely so the other window converges to the same state
// instead of flipping away from it — see useFullscreen's setFullscreen().
function requestBothFullscreen() {
    const entering = !document.fullscreenElement;
    toggleFullscreen();
    if (!isDisplayWindow && entering && !controllerFullscreen.value) {
        controllerFullscreen.value = true;
    }
    channel?.postMessage({ type: 'fullscreen', entering });
}

// The overlay closes on click *unless* this window is genuinely fullscreen —
// while it is, an incidental click shouldn't "minimize" back to the small
// card and leave the browser sitting fullscreen around it; Escape or the "f"
// shortcut (which exits fullscreen) are the ways out in that case.
function handleControllerFullscreenClick() {
    if (!isFullscreen.value) {
        closeControllerFullscreen();
    }
}

function openControllerFullscreen() {
    controllerFullscreen.value = true;
}

function closeControllerFullscreen() {
    controllerFullscreen.value = false;
}

const progressPercent = computed(() => (
    state.currentBestCase > 0 ? Math.round((state.comparisons / state.currentBestCase) * 100) : 100
));
// Whether it's safe to cast a vote on the current pending pair — the single
// choke point choose() checks, covering every entry point (hotkeys, card
// clicks, the comparison preview, and votes relayed from the display window).
const readyToVote = computed(() => file1Loaded.value && file2Loaded.value);
const refinementReady = computed(() => refinementFile1Loaded.value && refinementFile2Loaded.value);

watch(() => state.file1Url, () => {
    file1Loaded.value = false;
});
watch(() => state.file2Url, () => {
    file2Loaded.value = false;
});
watch(() => state.refinementFile1Url, () => {
    refinementFile1Loaded.value = false;
});
watch(() => state.refinementFile2Url, () => {
    refinementFile2Loaded.value = false;
});

function handleFile1Loaded(url) {
    if (url === state.file1Url) {
        file1Loaded.value = true;
    }
}

function handleFile2Loaded(url) {
    if (url === state.file2Url) {
        file2Loaded.value = true;
    }
}

function handleRefinementFile1Loaded(url) {
    if (url === state.refinementFile1Url) {
        refinementFile1Loaded.value = true;
    }
}

function handleRefinementFile2Loaded(url) {
    if (url === state.refinementFile2Url) {
        refinementFile2Loaded.value = true;
    }
}

function applyState(data) {
    Object.assign(state, data);
    broadcastState();
    notifyVoteApplied();
    updateGoal();
}

async function withRequest(request) {
    loading.value = true;
    error.value = null;

    try {
        const { data } = await request();
        applyState(data);
    } catch (e) {
        if (e.response && e.response.status === 409) {
            // A stale pending pair (e.g. another tab already answered it) —
            // the server's fresh state is authoritative, not an error to show.
            applyState(e.response.data);
        } else {
            error.value = 'Something went wrong talking to the server. Please try again.';
        }
    } finally {
        loading.value = false;
    }
}

function choose(isGreater) {
    if (loading.value || !state.exitSorting || !readyToVote.value) {
        return;
    }

    captureChosenFilename(isGreater);

    withRequest(() => axios.post(`/folders/${props.folder.id}/sort-order`, {
        file1: state.file1,
        file2: state.file2,
        isGreater,
    }));
}

function cancel() {
    if (loading.value) {
        return;
    }

    withRequest(() => axios.post(`/folders/${props.folder.id}/cancel`));
}

function chooseRefinement(isGreater) {
    if (loading.value || !state.refinementFile1 || !refinementReady.value) {
        return;
    }

    withRequest(() => axios.post(`/folders/${props.folder.id}/refine-order`, {
        file1: state.refinementFile1,
        file2: state.refinementFile2,
        isGreater,
    }));
}

function handleKeydown(event) {
    // 1/2 still choose file1/file2 while the comparison preview is open (it's
    // showing exactly that pair, so the shortcut stays meaningful there — the
    // preview also supports choosing via its own button or Space bar). But not
    // while browsing the full ranking slideshow — arbitrary images, not a pair —
    // or while a form field has focus.
    if (
        slideshowOpen.value
        || event.target.tagName === 'INPUT'
        || event.target.tagName === 'TEXTAREA'
        || event.target.tagName === 'SELECT'
    ) {
        return;
    }

    if (controllerFullscreen.value && event.key === 'Escape') {
        closeControllerFullscreen();
        return;
    }

    // Only meaningful once dual-monitor mode is actually in play — on the
    // controller once it's active, or on the display window at any time (it
    // exists for no other reason).
    if (event.key.toLowerCase() === 'f' && (isDisplayWindow || dualModeActive.value)) {
        requestBothFullscreen();
        return;
    }

    if (event.key !== '1' && event.key !== '2') {
        return;
    }

    const isGreater = event.key === '1';

    if (state.exitSorting) {
        voteOrBroadcast(isGreater);
    } else if (refiningRatings.value) {
        chooseRefinement(isGreater);
    }
}

onMounted(() => {
    document.addEventListener('keydown', handleKeydown);
});
onUnmounted(() => {
    document.removeEventListener('keydown', handleKeydown);
});
</script>

<template>
    <div
        v-if="isDisplayWindow"
        class="fixed inset-0 flex items-center justify-center bg-black text-white"
        data-testid="display-window"
    >
        <template v-if="state.exitSorting && state.file2Url">
            <img
                :src="state.file2Url"
                :alt="state.file2"
                class="h-full w-full object-contain"
                @load="handleDisplayImageLoad"
                @error="handleDisplayImageLoad"
            />
            <div
                v-if="!displayImageReady"
                class="pointer-events-none absolute inset-0 flex items-center justify-center"
                data-testid="display-loading"
            >
                <span class="h-16 w-16 animate-spin rounded-full border-4 border-white/30 border-t-white"></span>
            </div>
        </template>
        <p v-else class="text-2xl font-semibold">Waiting for the next pair…</p>
        <GoalOverlay :goal="goal" :celebrated-target="celebratedTarget" show-progress />
    </div>
    <div v-else class="mx-auto flex max-w-[1800px] flex-col gap-8 px-6 py-10 text-white">
        <div>
            <div class="mb-1 flex flex-wrap justify-between gap-x-4 text-xs text-white/60">
                <span>{{ state.comparisons }} of {{ state.currentBestCase }} comparisons done</span>
                <span>{{ state.remaining }} to go</span>
            </div>
            <div class="h-2 w-full overflow-hidden rounded-full bg-white/10">
                <div
                    class="h-full rounded-full bg-blue-600 transition-all duration-300"
                    :style="{ width: progressPercent + '%' }"
                ></div>
            </div>
        </div>

        <header class="flex flex-wrap items-center justify-between gap-4">
            <div>
                <a href="/" class="text-sm text-white/50 hover:text-white hover:underline">&larr; All folders</a>
                <h1 class="text-xl font-semibold">{{ folder.label }}</h1>
                <p class="text-lg">Placed: {{ placedFilenames.size }} / {{ state.sorted.length }}</p>
            </div>
            <div class="flex flex-wrap gap-2">
                <button
                    v-if="dualModeActive"
                    type="button"
                    class="rounded border border-white/20 px-4 py-2 text-sm hover:bg-white/10"
                    @click="exitDualMode"
                >
                    Exit dual-monitor mode
                </button>
                <button
                    v-else-if="displayWindowConnected"
                    type="button"
                    class="rounded border border-white/20 px-4 py-2 text-sm hover:bg-white/10"
                    @click="resumeDualMode"
                >
                    Resume dual-monitor mode
                </button>
                <button
                    v-else
                    type="button"
                    class="rounded border border-white/20 px-4 py-2 text-sm hover:bg-white/10"
                    @click="openDisplayWindow"
                >
                    Open second-monitor display
                </button>
                <button
                    type="button"
                    class="rounded border border-white/20 px-4 py-2 text-sm hover:bg-white/10 disabled:cursor-not-allowed disabled:opacity-50"
                    :disabled="loading"
                    @click="cancel"
                >
                    Cancel last choice
                </button>
            </div>
        </header>

        <GoalControl
            :goal="goal"
            :sorting-done="!state.exitSorting"
            :can-refine="Boolean(state.refinementFile1)"
            :refining="refiningRatings"
            @start="startGoal"
            @change="changeTarget"
            @clear="clearGoal"
        />

        <p v-if="error" role="alert" class="rounded bg-red-900/60 px-4 py-2 text-sm">
            {{ error }}
        </p>

        <OrderImport :folder="folder" :disabled="loading" @busy="loading = $event" @imported="applyState" />

        <div v-if="state.exitSorting && !dualModeActive" class="grid grid-cols-1 gap-8 sm:grid-cols-2">
            <ImageCompareCard
                :image-url="state.file1Url"
                :filename="state.file1"
                :disabled="loading || !readyToVote"
                hotkey="1"
                @select="choose(true)"
                @preview="openPreview(0)"
                @loaded="handleFile1Loaded"
            />
            <ImageCompareCard
                :image-url="state.file2Url"
                :filename="state.file2"
                :disabled="loading || !readyToVote"
                hotkey="2"
                @select="choose(false)"
                @preview="openPreview(1)"
                @loaded="handleFile2Loaded"
            />
        </div>
        <div v-else-if="state.exitSorting" class="flex flex-col items-center gap-3">
            <div class="w-full max-w-xl">
                <ImageCompareCard
                    :image-url="state.file1Url"
                    :filename="state.file1"
                    :disabled="loading || !readyToVote"
                    hotkey="1"
                    @select="choose(true)"
                    @preview="openControllerFullscreen"
                    @loaded="handleFile1Loaded"
                />
            </div>
            <p class="text-sm text-white/60">
                Image 2 is showing on the second-monitor display window — press <kbd>2</kbd> there or here to choose it.
            </p>
            <p v-if="!readyToVote" class="text-sm text-amber-300">
                Waiting for both screens to finish loading the next image…
            </p>
        </div>
        <div v-else class="flex flex-col gap-4">
            <p class="text-2xl font-semibold">Sorting done</p>

            <div v-if="!refiningRatings">
                <button
                    type="button"
                    class="rounded bg-blue-600 px-4 py-2 text-sm font-semibold text-white hover:bg-blue-500 disabled:cursor-not-allowed disabled:opacity-50"
                    :disabled="!state.refinementFile1"
                    @click="refiningRatings = true"
                >
                    Keep refining ratings
                </button>
                <p v-if="!state.refinementFile1" class="mt-2 text-sm text-white/60">
                    Every closely-rated pair has already been compared directly — nothing more to refine.
                </p>
            </div>

            <template v-else>
                <div v-if="state.refinementFile1" class="flex flex-col gap-4">
                    <p class="text-sm text-white/60">
                        Refining ratings: comparing the two closest-rated images not yet compared directly.
                    </p>
                    <div class="grid grid-cols-1 gap-8 sm:grid-cols-2">
                        <ImageCompareCard
                            :image-url="state.refinementFile1Url"
                            :filename="state.refinementFile1"
                            :disabled="loading"
                            hotkey="1"
                            @select="chooseRefinement(true)"
                            @loaded="handleRefinementFile1Loaded"
                        />
                        <ImageCompareCard
                            :image-url="state.refinementFile2Url"
                            :filename="state.refinementFile2"
                            :disabled="loading"
                            hotkey="2"
                            @select="chooseRefinement(false)"
                            @loaded="handleRefinementFile2Loaded"
                        />
                    </div>
                </div>
                <p v-else class="text-sm text-white/60">
                    Every closely-rated pair has already been compared directly — nothing more to refine.
                </p>
                <button
                    type="button"
                    class="self-start text-sm text-white/50 underline hover:text-white"
                    @click="refiningRatings = false"
                >
                    Stop refining
                </button>
            </template>
        </div>

        <div
            v-if="controllerFullscreen && state.file1Url"
            class="fixed inset-0 z-50 flex items-center justify-center bg-black"
            :class="isFullscreen ? 'cursor-default' : 'cursor-zoom-out'"
            data-testid="controller-fullscreen"
            @click="handleControllerFullscreenClick"
        >
            <!-- Shares file1Loaded with the (still-mounted, now covered)
                 ImageCompareCard rendering the same URL underneath — reported
                 here too rather than relying solely on that hidden card, so
                 the spinner doesn't depend on it staying mounted. -->
            <img
                :src="state.file1Url"
                :alt="state.file1"
                class="h-full w-full object-contain"
                @load="handleFile1Loaded(state.file1Url)"
                @error="handleFile1Loaded(state.file1Url)"
            />
            <div
                v-if="!file1Loaded"
                class="pointer-events-none absolute inset-0 flex items-center justify-center"
                data-testid="fullscreen-loading"
            >
                <span class="h-16 w-16 animate-spin rounded-full border-4 border-white/30 border-t-white"></span>
            </div>
        </div>

        <!-- Beside the full-screen views rather than inside them, so the
             banner survives the preview remounting (or closing) after a vote. -->
        <GoalOverlay
            :goal="goal"
            :celebrated-target="celebratedTarget"
            :show-progress="previewIndex !== null || controllerFullscreen"
        />

        <section>
            <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
                <h2 class="text-sm uppercase tracking-wide text-white/60">Current ranking</h2>
                <div class="inline-flex overflow-hidden rounded border border-white/20 text-sm">
                    <button
                        type="button"
                        class="px-3 py-1"
                        :class="rankingMode === 'deterministic' ? 'bg-white/20' : 'hover:bg-white/10'"
                        @click="rankingMode = 'deterministic'"
                    >
                        Strict order
                    </button>
                    <button
                        type="button"
                        class="px-3 py-1"
                        :class="rankingMode === 'elo' ? 'bg-white/20' : 'hover:bg-white/10'"
                        @click="rankingMode = 'elo'"
                    >
                        Rating order
                    </button>
                </div>
            </div>
            <p class="mb-3 text-xs text-white/50">
                <template v-if="rankingMode === 'deterministic'">
                    Exact order from your answers so far — anything below the pending comparison hasn't been placed yet.
                </template>
                <template v-else>
                    Elo rating from every vote so far — a full best-guess ranking even for pairs you haven't directly compared.
                </template>
            </p>
            <button
                type="button"
                class="mb-3 rounded bg-blue-600 px-4 py-2 text-sm font-semibold text-white hover:bg-blue-500 disabled:cursor-not-allowed disabled:opacity-50"
                :disabled="slideshowImages.length === 0"
                @click="openSlideshow()"
            >
                View slideshow ({{ slideshowImages.length }} images)
            </button>

            <p class="mb-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-white/50">
                <span class="inline-flex items-center gap-1.5">
                    <span class="inline-block h-2 w-2 rounded-full bg-green-400"></span>
                    Placed — position confirmed
                </span>
                <span class="inline-flex items-center gap-1.5">
                    <span class="inline-block h-2 w-2 rounded-full bg-amber-400"></span>
                    Not yet placed
                </span>
            </p>
            <ol class="max-h-96 list-decimal space-y-1 overflow-y-auto pl-16">
                <li v-for="(name, index) in rankingNames" :key="name">
                    <button
                        type="button"
                        class="text-left hover:underline"
                        :class="placedFilenames.has(name) ? 'text-green-400 hover:text-green-300' : 'text-amber-400/90 hover:text-amber-300'"
                        @click="openSlideshow(index)"
                    >{{ name }}</button>
                </li>
            </ol>
        </section>

        <RankingSlideshow
            v-if="previewIndex !== null"
            :key="previewGeneration"
            :images="previewImages"
            :start-index="previewIndex"
            selectable
            :disabled="loading"
            @select="chooseFromPreview"
            @close="closePreview"
        />

        <RankingSlideshow
            v-if="slideshowOpen"
            :images="slideshowImages"
            :start-index="slideshowStartIndex"
            @close="closeSlideshow"
        />
    </div>
</template>
