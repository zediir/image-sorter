import { computed, ref } from 'vue';

/**
 * Owns the two RankingSlideshow-backed views in SortApp.vue: the full ranking
 * slideshow (arbitrary browsing of whichever ranking is toggled on) and the
 * comparison preview (a full-screen look at just the pending pair, with
 * voting wired in) — plus the strict/rating toggle and "placed" bookkeeping
 * that both the ranking list and the preview rely on.
 *
 * @param {object} deps
 * @param {object} deps.state - the reactive comparison state
 * @param {(isGreater: boolean) => void} deps.choose - casts a vote from the preview
 */
export function useComparisonPreview({ state, choose }) {
    const rankingMode = ref('deterministic');
    const slideshowOpen = ref(false);
    // Which index the full-ranking slideshow should open on — 0 for the
    // "View slideshow" button, or a specific ranking-list entry when opened
    // by clicking a filename in the list.
    const slideshowStartIndex = ref(0);

    // null = comparison preview closed; 0/1 = open, showing image slot 0/1
    // (see previewImages — which underlying file lands in which slot can
    // flip, so this is a *display* position, not necessarily file1/file2
    // directly).
    const previewIndex = ref(null);
    // True when previewImages should show file2 in slot 0 and file1 in slot
    // 1 instead of the default order — see notifyVoteApplied() for why.
    const previewSwapped = ref(false);
    // Bumped whenever a vote lands while the preview is open, forcing
    // RankingSlideshow to remount (via :key) so its internal navigation
    // index actually jumps to the new previewIndex instead of preserving
    // wherever the user had manually navigated to.
    const previewGeneration = ref(0);
    // The filename that was just voted for, captured right before the
    // request is sent (while state.file1/file2 still reflect the *old*
    // pending pair) — used after the response lands to decide whether
    // previewImages needs swapping.
    const lastChosenFilename = ref(null);

    const rankingNames = computed(() => (rankingMode.value === 'elo' ? state.eloRanked : state.sorted));
    const rankingUrls = computed(() => (rankingMode.value === 'elo' ? state.eloRankedUrls : state.sortedUrls));
    const slideshowImages = computed(() => rankingNames.value.map((filename, i) => ({
        filename,
        url: rankingUrls.value[i],
    })));
    const previewImages = computed(() => {
        const pair = [
            { url: state.file1Url, filename: state.file1 },
            { url: state.file2Url, filename: state.file2 },
        ];

        return previewSwapped.value ? [pair[1], pair[0]] : pair;
    });
    // "Placed" is a property of the file itself (has SortService confirmed
    // its position via direct comparisons), not of which ranking is being
    // displayed — so the same set colors both the Strict and Rating lists
    // identically.
    const placedFilenames = computed(() => new Set(state.placedFilenames));

    function openPreview(index) {
        previewIndex.value = index;
        previewSwapped.value = false;
    }

    function closePreview() {
        previewIndex.value = null;
        previewSwapped.value = false;
    }

    function openSlideshow(index = 0) {
        slideshowStartIndex.value = index;
        slideshowOpen.value = true;
    }

    function closeSlideshow() {
        slideshowOpen.value = false;
    }

    // Call right before a vote request fires, while state.file1/file2 still
    // reflect the old pending pair — see notifyVoteApplied() below.
    function captureChosenFilename(isGreater) {
        if (previewIndex.value !== null) {
            lastChosenFilename.value = isGreater ? state.file1 : state.file2;
        }
    }

    // The preview's "select" event gives a *display* index (0 or 1), which —
    // once previewSwapped can flip the pair around — doesn't necessarily
    // line up with file1/file2 directly. Look up which actual file is
    // showing there instead of assuming index 0 means file1.
    function chooseFromPreview(displayIndex) {
        choose(previewImages.value[displayIndex].filename === state.file1);
    }

    // Call after a fresh state has just been applied (Object.assign'd)
    // following a vote.
    function notifyVoteApplied() {
        if (previewIndex.value === null) {
            return;
        }

        if (!state.exitSorting) {
            // Nothing left to compare — close the preview rather than
            // showing it stuck on a pair of null images.
            previewIndex.value = null;
            return;
        }

        // The candidate SortService is placing (file1) commonly persists
        // as-is across consecutive requests (it just gets compared against a
        // new pivot), regardless of which of the pair was actually voted
        // better — so the new file1 can easily be the exact file the user
        // just chose. If we left the preview showing slot 0 as-is, it would
        // look completely unchanged and the user couldn't tell whether their
        // click registered. So: whichever file would land in slot 0 by
        // default, if it's the one just chosen, swap the pair so the *other*
        // (guaranteed different) file is shown as slot 0 instead — "image 1"
        // from the user's point of view always means "the fresh one", never
        // whatever backend field it happens to be.
        previewSwapped.value = state.file1 === lastChosenFilename.value;
        previewIndex.value = 0;
        previewGeneration.value++;
    }

    return {
        rankingMode,
        rankingNames,
        rankingUrls,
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
    };
}
