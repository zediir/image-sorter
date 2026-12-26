import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import axios from 'axios';
import OrderImport from './OrderImport.vue';

vi.mock('axios', () => ({
    default: {
        post: vi.fn(),
        get: vi.fn(),
    },
}));

const FOLDERS = [
    { id: 7, label: 'all', path: 'C:\\all' },
    { id: 8, label: 'other', path: 'C:\\other' },
];

function preview(overrides = {}) {
    return {
        matched: 5,
        renamed: 3,
        different: 0,
        ambiguous: 0,
        sourceFiles: 20,
        targetFiles: 6,
        sourceHasVotes: true,
        targetHasVotes: false,
        ...overrides,
    };
}

function button(wrapper, text) {
    return wrapper.findAll('button').find((b) => b.text() === text);
}

async function openWithSource(previewData = preview()) {
    axios.get.mockImplementation((url) => Promise.resolve({
        data: url === '/folders/42/order-imports' ? FOLDERS : previewData,
    }));

    const wrapper = mount(OrderImport, { props: { folder: { id: 42, label: 'top' } } });
    await wrapper.find('button').trigger('click');
    await flushPromises();
    await wrapper.find('select').setValue(7);
    await flushPromises();

    return wrapper;
}

beforeEach(() => {
    vi.resetAllMocks();
});

afterEach(() => {
    vi.useRealTimers();
});

describe('OrderImport', () => {
    it('shows how far the comparison has come until it finishes', async () => {
        vi.useFakeTimers();
        let finish;
        let percent = 40;
        axios.get.mockImplementation((url) => {
            if (url.endsWith('/progress')) {
                return Promise.resolve({ data: { percent } });
            }

            return url === '/folders/42/order-imports'
                ? Promise.resolve({ data: FOLDERS })
                : new Promise((resolve) => { finish = () => resolve({ data: preview() }); });
        });
        const wrapper = mount(OrderImport, { props: { folder: { id: 42, label: 'top' } } });
        await wrapper.find('button').trigger('click');
        await vi.advanceTimersByTimeAsync(0);
        await wrapper.find('select').setValue(7);

        expect(wrapper.find('progress').attributes('value')).toBeUndefined();

        await vi.advanceTimersByTimeAsync(250);
        expect(axios.get).toHaveBeenLastCalledWith('/folders/42/order-imports/7/progress');
        expect(wrapper.find('progress').element.value).toBe(40);
        expect(wrapper.find('[data-testid="import-progress"]').text()).toContain('40%');

        percent = 80;
        await vi.advanceTimersByTimeAsync(250);
        expect(wrapper.find('progress').element.value).toBe(80);

        finish();
        await vi.advanceTimersByTimeAsync(0);
        const calls = axios.get.mock.calls.length;
        await vi.advanceTimersByTimeAsync(1000);
        expect(wrapper.find('progress').exists()).toBe(false);
        expect(axios.get).toHaveBeenCalledTimes(calls);
        wrapper.unmount();
    });

    it('says when a shared filename is a different picture', async () => {
        const wrapper = await openWithSource(preview({ different: 2 }));

        expect(wrapper.find('[data-testid="import-different"]').text()).toContain('2 skipped');
    });

    it('shows how many images match before importing', async () => {
        const wrapper = await openWithSource(preview({ ambiguous: 1 }));

        expect(axios.get).toHaveBeenLastCalledWith('/folders/42/order-imports/7');
        expect(wrapper.find('[data-testid="import-preview"]').text()).toContain('5 of this folder\'s 6 images match');
        expect(wrapper.text()).toContain('1 skipped');
        expect(axios.post).not.toHaveBeenCalled();
    });

    it('imports and hands over the new state without the summary', async () => {
        const wrapper = await openWithSource();
        axios.post.mockResolvedValue({
            data: { file1: 'x.jpg', import: { matched: 5, votesAdded: 9, conflicts: 0, ambiguous: 0 } },
        });

        await button(wrapper, 'Import').trigger('click');
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/order-imports', { source_folder_id: 7, merge: false });
        expect(wrapper.emitted('imported')).toEqual([[{ file1: 'x.jpg' }]]);
        expect(wrapper.emitted('busy')).toEqual([[true], [false]]);
        expect(wrapper.text()).toContain('imported 9 votes');
    });

    it('asks before merging into existing votes, and merges only once agreed', async () => {
        const wrapper = await openWithSource();
        axios.post.mockRejectedValueOnce({
            response: { status: 409, data: { needsMerge: true, preview: preview({ targetHasVotes: true }) } },
        });

        await button(wrapper, 'Import').trigger('click');
        await flushPromises();

        expect(wrapper.find('[data-testid="merge-question"]').text()).toContain('your existing votes win');
        expect(wrapper.emitted('imported')).toBeUndefined();

        axios.post.mockResolvedValueOnce({
            data: { file1: null, import: { matched: 5, votesAdded: 4, conflicts: 2, ambiguous: 0 } },
        });
        await button(wrapper, 'Merge').trigger('click');
        await flushPromises();

        expect(axios.post).toHaveBeenLastCalledWith('/folders/42/order-imports', { source_folder_id: 7, merge: true });
        expect(wrapper.text()).toContain('over 2 conflicting votes');
    });

    it('leaves everything alone when the merge is declined', async () => {
        const wrapper = await openWithSource();
        axios.post.mockRejectedValueOnce({
            response: { status: 409, data: { needsMerge: true, preview: preview() } },
        });
        await button(wrapper, 'Import').trigger('click');
        await flushPromises();

        await button(wrapper, 'Cancel').trigger('click');

        expect(axios.post).toHaveBeenCalledTimes(1);
        expect(wrapper.find('select').exists()).toBe(false);
    });

    it('withdraws the merge question when another folder is picked', async () => {
        const wrapper = await openWithSource();
        axios.post.mockRejectedValueOnce({
            response: { status: 409, data: { needsMerge: true, preview: preview() } },
        });
        await button(wrapper, 'Import').trigger('click');
        await flushPromises();

        await wrapper.find('select').setValue(8);
        await flushPromises();

        expect(wrapper.find('[data-testid="merge-question"]').exists()).toBe(false);
        expect(button(wrapper, 'Import')).toBeDefined();
    });

    it('cannot import from a folder with nothing to offer', async () => {
        for (const useless of [{ matched: 1 }, { sourceHasVotes: false }]) {
            const wrapper = await openWithSource(preview(useless));

            expect(button(wrapper, 'Import').attributes('disabled')).toBeDefined();
        }
    });

    it('shows the validation message when the server refuses', async () => {
        const wrapper = await openWithSource();
        axios.post.mockRejectedValue({
            response: { status: 422, data: { errors: { source_folder_id: ['Nothing in common.'] } } },
        });

        await button(wrapper, 'Import').trigger('click');
        await flushPromises();

        expect(wrapper.find('[role="alert"]').text()).toBe('Nothing in common.');
    });
});
