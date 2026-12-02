<script setup>
import { reactive, ref } from 'vue';
import axios from 'axios';

const props = defineProps({
    folders: { type: Array, required: true },
});

const folders = reactive([...props.folders]);
const newPath = ref('');
const error = ref(null);
const submitting = ref(false);

async function addFolder() {
    const path = newPath.value.trim();

    if (!path || submitting.value) {
        return;
    }

    submitting.value = true;
    error.value = null;

    try {
        const { data } = await axios.post('/folders', { path });
        window.location.href = `/folders/${data.id}`;
    } catch (e) {
        error.value = e.response?.data?.errors?.path?.[0] ?? 'Could not add that folder.';
        submitting.value = false;
    }
}
</script>

<template>
    <div class="mx-auto flex max-w-2xl flex-col gap-8 px-6 py-10 text-white">
        <h1 class="text-2xl font-semibold">Image folders</h1>

        <ul class="flex flex-col gap-2">
            <li v-for="folder in folders" :key="folder.id">
                <a
                    class="block rounded border border-white/10 px-4 py-3 hover:bg-white/10"
                    :href="`/folders/${folder.id}`"
                >
                    <span class="font-medium">{{ folder.label }}</span>
                    <span class="block text-sm text-white/50">{{ folder.path }}</span>
                </a>
            </li>
            <li v-if="folders.length === 0" class="text-white/50">
                No folders yet — add one below.
            </li>
        </ul>

        <form class="flex flex-col gap-2" @submit.prevent="addFolder">
            <label for="path" class="text-sm text-white/70">Add a folder path</label>
            <div class="flex gap-2">
                <input
                    id="path"
                    v-model="newPath"
                    type="text"
                    placeholder="C:\Users\you\Pictures\wallpapers"
                    class="flex-1 rounded border border-white/20 bg-transparent px-3 py-2 text-white placeholder:text-white/30"
                />
                <button
                    type="submit"
                    class="rounded bg-blue-600 px-4 py-2 font-semibold hover:bg-blue-500 disabled:cursor-not-allowed disabled:opacity-50"
                    :disabled="submitting"
                >
                    Add
                </button>
            </div>
            <p v-if="error" role="alert" class="text-sm text-red-400">{{ error }}</p>
        </form>
    </div>
</template>
