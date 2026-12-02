import './bootstrap';
import { createApp } from 'vue';
import SortApp from './components/SortApp.vue';
import FolderPicker from './components/FolderPicker.vue';

const sortEl = document.getElementById('app');

if (sortEl) {
    const initialState = JSON.parse(atob(sortEl.dataset.initialState));
    const folder = JSON.parse(atob(sortEl.dataset.folder));

    createApp(SortApp, { initialState, folder }).mount(sortEl);
}

const pickerEl = document.getElementById('folder-picker');

if (pickerEl) {
    const folders = JSON.parse(atob(pickerEl.dataset.folders));

    createApp(FolderPicker, { folders }).mount(pickerEl);
}
