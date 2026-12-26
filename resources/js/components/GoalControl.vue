<script setup>
import { computed, nextTick, ref } from 'vue';

const props = defineProps({
    goal: { type: Object, default: null }, // { target, done, reached }
    sortingDone: { type: Boolean, default: false },
    canRefine: { type: Boolean, default: false },
    refining: { type: Boolean, default: false },
});

const emit = defineEmits(['start', 'change', 'clear']);

const DEFAULT_TARGET = 100;

// null, or which event the open form will emit: 'start' counts from now,
// 'change' keeps the progress made so far.
const editing = ref(null);
const target = ref(DEFAULT_TARGET);
const input = ref(null);

const percent = computed(() => Math.min(100, Math.round((props.goal.done / props.goal.target) * 100)));
const isStuck = computed(() => props.goal && !props.goal.reached && props.sortingDone);

async function edit(action) {
    editing.value = action;
    target.value = props.goal?.target ?? DEFAULT_TARGET;
    await nextTick();
    input.value.focus();
    input.value.select();
}

function submit() {
    if (!Number.isInteger(target.value) || target.value < 1) {
        return;
    }

    // The 1/2 voting hotkeys are ignored while a field has focus.
    input.value.blur();
    emit(editing.value, target.value);
    editing.value = null;
}
</script>

<template>
    <section class="flex flex-col gap-2 text-sm" data-testid="goal-control">
        <form v-if="editing" class="flex flex-wrap items-center gap-2" @submit.prevent="submit">
            <label for="rating-goal">Ratings to do:</label>
            <input
                id="rating-goal"
                ref="input"
                v-model.number="target"
                type="number"
                min="1"
                step="1"
                required
                class="w-24 rounded border border-white/20 bg-neutral-800 px-3 py-2"
            />
            <button type="submit" class="rounded bg-emerald-700 px-4 py-2 font-semibold hover:bg-emerald-600">
                {{ editing === 'change' ? 'Save' : 'Start' }}
            </button>
            <button
                type="button"
                class="rounded border border-white/20 px-4 py-2 hover:bg-white/10"
                @click="editing = null"
            >
                Cancel
            </button>
        </form>

        <div v-else-if="goal" class="flex flex-wrap items-center gap-3">
            <span>{{ goal.reached ? 'Goal reached:' : 'Goal:' }} {{ goal.done }} / {{ goal.target }}</span>
            <div class="h-2 w-40 overflow-hidden rounded-full bg-white/10">
                <div
                    class="h-full rounded-full bg-emerald-500 transition-all duration-300"
                    :style="{ width: percent + '%' }"
                ></div>
            </div>
            <template v-if="goal.reached">
                <button
                    type="button"
                    class="rounded border border-white/20 px-3 py-1 hover:bg-white/10"
                    @click="$emit('start', goal.target)"
                >
                    Another {{ goal.target }}
                </button>
                <button
                    type="button"
                    class="rounded border border-white/20 px-3 py-1 hover:bg-white/10"
                    @click="edit('start')"
                >
                    New goal
                </button>
            </template>
            <button
                v-else
                type="button"
                class="rounded border border-white/20 px-3 py-1 hover:bg-white/10"
                @click="edit('change')"
            >
                Change
            </button>
            <button
                type="button"
                class="rounded border border-white/20 px-3 py-1 hover:bg-white/10"
                @click="$emit('clear')"
            >
                Clear
            </button>
        </div>

        <button
            v-else
            type="button"
            class="self-start rounded border border-white/20 px-4 py-2 hover:bg-white/10"
            @click="edit('start')"
        >
            Set a goal
        </button>

        <p v-if="isStuck && !canRefine" class="text-white/60">
            Sorting done, {{ goal.done }} of {{ goal.target }}. There are no pairs left to refine, but your goal is
            kept for when this folder gets more images.
        </p>
        <p v-else-if="isStuck && !refining" class="text-white/60">
            Sorting done, {{ goal.done }} of {{ goal.target }}. Keep refining ratings to reach your goal.
        </p>
    </section>
</template>
