<script setup>
import { ref, watch } from 'vue';

const props = defineProps({
    imageUrl: { type: String, required: true },
    filename: { type: String, required: true },
    disabled: { type: Boolean, default: false },
    hotkey: { type: String, default: null },
});

const emit = defineEmits(['select', 'preview', 'loaded']);

// False whenever imageUrl points at something the <img> hasn't actually
// finished loading yet — the "This one is better" button stays disabled
// until then, so a vote can never be cast against a not-yet-visible image.
// Reset on every imageUrl change (a fresh pair, or a swap), not just once.
const imageReady = ref(false);

watch(() => props.imageUrl, () => {
    imageReady.value = false;
}, { immediate: true });

function markReady() {
    imageReady.value = true;
    emit('loaded', props.imageUrl);
}
</script>

<template>
    <div class="flex flex-col items-center gap-4">
        <button
            type="button"
            class="relative block cursor-zoom-in overflow-hidden rounded-lg border border-white/10 bg-black/20 p-0"
            @click="$emit('preview')"
        >
            <img
                :src="imageUrl"
                :alt="filename"
                class="max-h-[75vh] w-full object-contain"
                @load="markReady"
                @error="markReady"
            />
            <div
                v-if="!imageReady"
                class="pointer-events-none absolute inset-0 flex items-center justify-center bg-black/40"
                data-testid="image-loading"
            >
                <span class="h-10 w-10 animate-spin rounded-full border-4 border-white/30 border-t-white"></span>
            </div>
        </button>
        <button
            type="button"
            class="rounded bg-blue-600 px-6 py-3 text-lg font-bold text-white transition hover:bg-blue-500 disabled:cursor-not-allowed disabled:opacity-50"
            :disabled="disabled || !imageReady"
            @click="$emit('select')"
        >
            This one is better<span v-if="hotkey" class="font-normal text-white/70"> ({{ hotkey }})</span>
        </button>
    </div>
</template>
