<script setup>
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';

const props = defineProps({
    images: { type: Array, required: true }, // [{ url, filename }]
    startIndex: { type: Number, default: 0 },
    // When true, shows a "Choose this image" action (button, Space bar) that
    // emits 'select' with the currently-displayed index — used when this is
    // browsing a two-image comparison pair rather than the full ranking.
    selectable: { type: Boolean, default: false },
    disabled: { type: Boolean, default: false },
});

const emit = defineEmits(['close', 'select']);

const index = ref(props.startIndex);

const total = computed(() => props.images.length);
const current = computed(() => props.images[index.value]);
const canPrev = computed(() => index.value > 0);
const canNext = computed(() => index.value < total.value - 1);

// False whenever the currently-displayed image hasn't actually finished
// loading yet — mirrors ImageCompareCard's own gating, since this is the
// other place a "select" vote can be cast from (the comparison preview).
// Reset every time the displayed image changes (navigating, or a fresh
// image swapped in after a vote).
const imageReady = ref(false);

watch(() => current.value?.url, () => {
    imageReady.value = false;
}, { immediate: true });

function markReady() {
    imageReady.value = true;
}

function prev() {
    if (canPrev.value) {
        index.value--;
    }
}

function next() {
    if (canNext.value) {
        index.value++;
    }
}

function selectCurrent() {
    if (props.selectable && !props.disabled && imageReady.value) {
        emit('select', index.value);
    }
}

function handleKeydown(event) {
    if (event.key === 'ArrowLeft') {
        prev();
    } else if (event.key === 'ArrowRight') {
        next();
    } else if (event.key === 'Escape') {
        emit('close');
    } else if (event.key === ' ' && props.selectable) {
        event.preventDefault(); // don't let Space scroll the page behind the overlay
        selectCurrent();
    }
}

onMounted(() => document.addEventListener('keydown', handleKeydown));
onUnmounted(() => document.removeEventListener('keydown', handleKeydown));
</script>

<template>
    <div class="fixed inset-0 z-50 flex flex-col bg-black/95" data-testid="ranking-slideshow">
        <div class="relative flex flex-1 items-center justify-center overflow-hidden">
            <button
                type="button"
                class="absolute inset-y-0 left-0 z-0 w-1/2 disabled:cursor-default"
                :class="canPrev ? 'cursor-w-resize' : ''"
                :disabled="!canPrev"
                aria-label="Previous image"
                @click="prev"
            ></button>
            <button
                type="button"
                class="absolute inset-y-0 right-0 z-0 w-1/2 disabled:cursor-default"
                :class="canNext ? 'cursor-e-resize' : ''"
                :disabled="!canNext"
                aria-label="Next image"
                @click="next"
            ></button>

            <img
                :src="current.url"
                :alt="current.filename"
                class="pointer-events-none relative z-[1] max-h-full max-w-full object-contain"
                @load="markReady"
                @error="markReady"
            />

            <div
                v-if="!imageReady"
                class="pointer-events-none absolute inset-0 z-[1] flex items-center justify-center"
                data-testid="slideshow-loading"
            >
                <span class="h-12 w-12 animate-spin rounded-full border-4 border-white/30 border-t-white"></span>
            </div>

            <span
                v-if="canPrev"
                class="pointer-events-none absolute left-4 z-[1] text-4xl text-white/40"
                aria-hidden="true"
            >&lsaquo;</span>
            <span
                v-if="canNext"
                class="pointer-events-none absolute right-4 z-[1] text-4xl text-white/40"
                aria-hidden="true"
            >&rsaquo;</span>

            <div
                class="pointer-events-none absolute top-4 left-1/2 z-10 -translate-x-1/2 rounded bg-black/60 px-3 py-1 text-sm font-semibold text-white"
            >
                {{ index + 1 }} / {{ total }}
            </div>

            <button
                type="button"
                class="absolute right-4 top-4 z-10 rounded bg-white/10 px-3 py-1 text-2xl leading-none text-white hover:bg-white/20"
                aria-label="Close"
                @click="$emit('close')"
            >
                &times;
            </button>
        </div>

        <div class="z-10 flex flex-col items-center gap-3 pb-4 pt-2">
            <button
                v-if="selectable"
                type="button"
                class="rounded bg-blue-600 px-6 py-2 text-sm font-semibold text-white hover:bg-blue-500 disabled:cursor-not-allowed disabled:opacity-50"
                :disabled="disabled || !imageReady"
                @click="selectCurrent"
            >
                Choose this image
            </button>
            <p class="text-center text-sm text-white/70">{{ current.filename }}</p>
        </div>
    </div>
</template>
