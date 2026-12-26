<script setup>
defineProps({
    goal: { type: Object, default: null }, // { target, done, reached }
    // The target to congratulate on, or null when the banner isn't showing.
    celebratedTarget: { type: Number, default: null },
    showProgress: { type: Boolean, default: false },
});
</script>

<template>
    <!-- Never takes clicks, keys, or focus: voting carries on underneath. -->
    <div class="pointer-events-none fixed inset-0 z-[60]" data-testid="goal-overlay">
        <p
            v-if="showProgress && goal"
            class="absolute left-4 top-4 rounded bg-black/40 px-2 py-1 text-xs text-white/50"
            data-testid="goal-progress"
        >
            {{ goal.done }} / {{ goal.target }}<template v-if="goal.reached"> · Goal reached</template>
        </p>
        <div role="status" class="absolute inset-x-0 top-16 flex justify-center px-4">
            <p
                v-if="celebratedTarget !== null"
                class="rounded-lg bg-emerald-600 px-8 py-4 text-center text-2xl font-semibold text-white shadow-2xl motion-safe:animate-[goal-pop_400ms_ease-out]"
                data-testid="goal-banner"
            >
                🎉 Goal reached: {{ celebratedTarget }} {{ celebratedTarget === 1 ? 'rating' : 'ratings' }}!
            </p>
        </div>
    </div>
</template>
