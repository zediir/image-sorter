<script setup>
import { computed, onUnmounted, ref, watch } from 'vue';
import axios from 'axios';

const props = defineProps({
    folder: { type: Object, required: true },
    disabled: { type: Boolean, default: false },
});

const emit = defineEmits(['imported', 'busy']);

const open = ref(false);
const folders = ref([]);
const sourceId = ref(null);
const preview = ref(null);
const checking = ref(false);
const importing = ref(false);
// Set once the server says this folder already has votes (409): nothing has
// been changed yet, and the import only goes ahead if the user agrees.
const askingToMerge = ref(false);
const summary = ref(null);
const error = ref(null);

// null while the server hasn't said: the bar is then indeterminate.
const percent = ref(null);
const working = computed(() => checking.value || importing.value);
const workLabel = computed(() => {
    if (importing.value && percent.value === null) {
        return 'Importing…';
    }

    return percent.value === null ? 'Comparing images…' : `Comparing images… ${percent.value}%`;
});

const baseUrl = `/folders/${props.folder.id}/order-imports`;

async function openPanel() {
    open.value = true;
    sourceId.value = null;
    summary.value = null;
    error.value = null;

    try {
        const { data } = await axios.get(baseUrl);
        folders.value = data;
    } catch {
        error.value = 'Could not load the list of folders.';
    }
}

function closePanel() {
    open.value = false;
    sourceId.value = null;
}

watch(sourceId, async (id) => {
    preview.value = null;
    askingToMerge.value = false;
    checking.value = id !== null;

    if (id === null) {
        return;
    }

    error.value = null;

    try {
        const { data } = await axios.get(`${baseUrl}/${id}`);

        // Comparing contents can take a while; ignore an answer about a
        // folder that's no longer the selected one.
        if (sourceId.value === id) {
            preview.value = data;
        }
    } catch {
        if (sourceId.value === id) {
            error.value = 'Could not compare the two folders.';
        }
    } finally {
        if (sourceId.value === id) {
            checking.value = false;
        }
    }
});

const POLL_INTERVAL = 250;
let pollTimer = null;

function stopPolling() {
    clearTimeout(pollTimer);
    pollTimer = null;
    percent.value = null;
}

function pollSoon() {
    const timer = setTimeout(async () => {
        const id = sourceId.value;
        let latest = null;

        try {
            const { data } = await axios.get(`${baseUrl}/${id}/progress`);
            latest = data.percent ?? null;
        } catch {
            // Only the bar suffers; the comparison itself reports its own errors.
        }

        // The work ended, or moved on to another folder, while this was in flight.
        if (pollTimer === timer) {
            percent.value = latest;
            pollSoon();
        }
    }, POLL_INTERVAL);
    pollTimer = timer;
}

watch([working, sourceId], ([isWorking]) => {
    stopPolling();

    if (isWorking) {
        pollSoon();
    }
});

onUnmounted(stopPolling);

async function runImport(merge) {
    if (importing.value || props.disabled) {
        return;
    }

    importing.value = true;
    error.value = null;
    emit('busy', true);

    try {
        const { data } = await axios.post(baseUrl, { source_folder_id: sourceId.value, merge });
        const { import: result, ...state } = data;
        summary.value = result;
        emit('imported', state);
        closePanel();
    } catch (e) {
        if (e.response?.status === 409 && e.response.data?.needsMerge) {
            askingToMerge.value = true;
            preview.value = e.response.data.preview;
        } else {
            error.value = e.response?.data?.errors?.source_folder_id?.[0] ?? 'Could not import that order.';
        }
    } finally {
        importing.value = false;
        emit('busy', false);
    }
}
</script>

<template>
    <section class="text-sm">
        <div v-if="!open" class="flex flex-wrap items-center gap-3">
            <button
                type="button"
                class="rounded border border-white/20 px-4 py-2 hover:bg-white/10 disabled:cursor-not-allowed disabled:opacity-50"
                :disabled="disabled"
                @click="openPanel"
            >
                Import order from another folder…
            </button>
            <p v-if="summary" role="status" class="text-white/60">
                Matched {{ summary.matched }} images and imported {{ summary.votesAdded }} votes.
                <template v-if="summary.conflicts > 0">
                    Kept your existing choice over {{ summary.conflicts }} conflicting votes.
                </template>
            </p>
        </div>

        <div v-else class="flex max-w-2xl flex-col gap-3 rounded border border-white/20 p-4">
            <label :for="`import-source-${folder.id}`">Import the order of the images this folder shares with:</label>
            <select
                :id="`import-source-${folder.id}`"
                v-model="sourceId"
                class="rounded border border-white/20 bg-neutral-800 px-3 py-2"
                :disabled="importing"
            >
                <option :value="null" disabled>Choose a folder</option>
                <option v-for="option in folders" :key="option.id" :value="option.id">
                    {{ option.label }} — {{ option.path }}
                </option>
            </select>

            <div v-if="working" class="flex flex-col gap-1 text-white/60" data-testid="import-progress">
                <span :id="`import-progress-${folder.id}`">{{ workLabel }}</span>
                <progress
                    class="h-2 w-full accent-blue-600"
                    max="100"
                    :value="percent ?? undefined"
                    :aria-labelledby="`import-progress-${folder.id}`"
                ></progress>
            </div>
            <div v-if="preview" class="text-white/60" data-testid="import-preview">
                <p>
                    {{ preview.matched }} of this folder's {{ preview.targetFiles }} images match<template v-if="preview.renamed > 0">
                    ({{ preview.renamed }} under a different filename)</template>.
                </p>
                <p v-if="preview.different > 0" data-testid="import-different">
                    {{ preview.different }} skipped, because the filename is the same but the picture isn't.
                </p>
                <p v-if="preview.ambiguous > 0">
                    {{ preview.ambiguous }} skipped, because the same image exists more than once.
                </p>
                <p v-if="!preview.sourceHasVotes">That folder hasn't been sorted yet.</p>
            </div>
            <p v-if="error" role="alert" class="text-red-400">{{ error }}</p>

            <p v-if="askingToMerge" data-testid="merge-question">
                This folder already has votes. Merge the imported order into them?
                Where they disagree, your existing votes win.
            </p>
            <div class="flex gap-2">
                <button
                    type="button"
                    class="rounded bg-blue-600 px-4 py-2 font-semibold hover:bg-blue-500 disabled:cursor-not-allowed disabled:opacity-50"
                    :disabled="disabled || importing || !preview || preview.matched < 2 || !preview.sourceHasVotes"
                    @click="runImport(askingToMerge)"
                >
                    {{ askingToMerge ? 'Merge' : 'Import' }}
                </button>
                <button
                    type="button"
                    class="rounded border border-white/20 px-4 py-2 hover:bg-white/10"
                    :disabled="importing"
                    @click="closePanel"
                >
                    Cancel
                </button>
            </div>
        </div>
    </section>
</template>
