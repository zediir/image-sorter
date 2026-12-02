import { beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import axios from 'axios';
import FolderPicker from './FolderPicker.vue';

vi.mock('axios', () => ({
    default: {
        post: vi.fn(),
    },
}));

const FOLDERS = [
    { id: 1, label: 'images', path: 'C:\\project\\storage\\app\\public\\images' },
    { id: 2, label: 'wallpapers', path: 'C:\\Users\\zediir\\Pictures\\wallpapers' },
];

function mountPicker(folders = FOLDERS) {
    return mount(FolderPicker, { props: { folders } });
}

beforeEach(() => {
    vi.clearAllMocks();
    delete window.location;
    window.location = { href: '' };
});

describe('FolderPicker', () => {
    it('lists the existing folders with their label and path', () => {
        const wrapper = mountPicker();
        const links = wrapper.findAll('a');

        expect(links).toHaveLength(2);
        expect(links[0].attributes('href')).toBe('/folders/1');
        expect(links[0].text()).toContain('images');
        expect(links[0].text()).toContain('C:\\project\\storage\\app\\public\\images');
    });

    it('shows a message when there are no folders yet', () => {
        const wrapper = mountPicker([]);

        expect(wrapper.text()).toMatch(/no folders yet/i);
    });

    it('submits the new path and navigates to the created folder', async () => {
        axios.post.mockResolvedValueOnce({ data: { id: 3, label: 'new-folder', path: 'C:\\new-folder' } });

        const wrapper = mountPicker();
        await wrapper.get('input#path').setValue('C:\\new-folder');
        await wrapper.get('form').trigger('submit');
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders', { path: 'C:\\new-folder' });
        expect(window.location.href).toBe('/folders/3');
    });

    it('does not submit an empty or whitespace-only path', async () => {
        const wrapper = mountPicker();
        await wrapper.get('input#path').setValue('   ');
        await wrapper.get('form').trigger('submit');
        await flushPromises();

        expect(axios.post).not.toHaveBeenCalled();
    });

    it('shows a validation error from the server without navigating away', async () => {
        const validationError = new Error('validation failed');
        validationError.response = { data: { errors: { path: ['That path does not exist or is not a readable directory.'] } } };
        axios.post.mockRejectedValueOnce(validationError);

        const wrapper = mountPicker();
        await wrapper.get('input#path').setValue('Z:\\does-not-exist');
        await wrapper.get('form').trigger('submit');
        await flushPromises();

        expect(wrapper.get('[role="alert"]').text()).toMatch(/does not exist/i);
        expect(window.location.href).toBe('');
    });
});
