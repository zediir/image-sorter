import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import axios from 'axios';
import SortApp from './SortApp.vue';

vi.mock('axios', () => ({
    default: {
        post: vi.fn(),
        get: vi.fn(),
    },
}));

const FOLDER = { id: 42, label: 'wallpapers' };

function baseState(overrides = {}) {
    return {
        file1: 'a.jpg',
        file2: 'b.jpg',
        file1Url: '/folders/42/image/a.jpg',
        file2Url: '/folders/42/image/b.jpg',
        exitSorting: true,
        totalSorted: 2,
        comparisons: 3,
        currentBestCase: 5,
        remaining: 2,
        sorted: ['a.jpg', 'b.jpg'],
        sortedUrls: ['/folders/42/image/a.jpg', '/folders/42/image/b.jpg'],
        eloRanked: ['b.jpg', 'a.jpg'],
        eloRankedUrls: ['/folders/42/image/b.jpg', '/folders/42/image/a.jpg'],
        placedFilenames: ['b.jpg'],
        refinementFile1: null,
        refinementFile2: null,
        refinementFile1Url: null,
        refinementFile2Url: null,
        voteCount: 3,
        ...overrides,
    };
}

// SortApp registers a document-level keydown listener for the 1/2 hotkeys, so
// mounted instances must be unmounted between tests — otherwise every previous
// test's still-mounted SortApp also reacts to a keydown dispatched later.
let mountedWrapper;

function mountApp(initialState = baseState(), folder = FOLDER) {
    mountedWrapper = mount(SortApp, { props: { initialState, folder } });

    return mountedWrapper;
}

// BroadcastChannel delivery is asynchronous but not tied to Vue's/Promise
// microtask queue, so a bare setTimeout(resolve, 0) can occasionally resolve
// before a message actually arrives under system load. A small real delay is
// more reliable than a 0ms one for these round-trip waits.
function channelTick() {
    return new Promise((resolve) => setTimeout(resolve, 10));
}

// Voting is gated on the pending pair's images having actually finished
// loading (see ImageCompareCard's 'loaded' event / SortApp's readyToVote) —
// jsdom never fires a real 'load' event on its own (no network), so any test
// that needs to cast a vote must simulate every currently-rendered <img>
// finishing its load first.
async function loadAllImages(wrapper) {
    await Promise.all(wrapper.findAll('img').map((img) => img.trigger('load')));
}

// jsdom doesn't define document.fullscreenElement at all, so it can't be
// spied on directly (vi.spyOn requires the property to already exist) —
// define it as a configurable getter instead. Also, jsdom doesn't actually
// fire fullscreenchange just because requestFullscreen() was mocked, so
// tests simulate the browser "finishing" entering fullscreen by calling this
// and then dispatching the event themselves. Pass null to remove the stub.
function stubFullscreenElement(value) {
    if (value === null) {
        delete document.fullscreenElement;
        return;
    }

    Object.defineProperty(document, 'fullscreenElement', {
        configurable: true,
        get: () => value,
    });
}

beforeEach(() => {
    vi.clearAllMocks();
});

afterEach(() => {
    mountedWrapper?.unmount();
    mountedWrapper = null;
});

describe('SortApp', () => {
    it('shows the folder label, back link, and stats when a comparison is pending', () => {
        const wrapper = mountApp();

        expect(wrapper.text()).toContain('wallpapers');
        expect(wrapper.get('a[href="/"]').text()).toMatch(/all folders/i);
        expect(wrapper.text()).toContain('Placed: 1 / 2');
        expect(wrapper.text()).toContain('3 of 5 comparisons done');
        expect(wrapper.text()).toContain('2 to go');
        expect(wrapper.findAll('img')).toHaveLength(2);
        expect(wrapper.text()).toContain('This one is better');
    });

    it('sizes the progress bar fill from comparisons done vs total', () => {
        const wrapper = mountApp(baseState({ comparisons: 3, currentBestCase: 5 }));

        const fill = wrapper.find('.bg-blue-600');
        expect(fill.attributes('style')).toContain('width: 60%');
    });

    it('shows a full progress bar once sorting is done', () => {
        const wrapper = mountApp(baseState({
            exitSorting: false, file1: null, file2: null, comparisons: 7, currentBestCase: 7, remaining: 0,
        }));

        const fill = wrapper.find('.bg-blue-600');
        expect(fill.attributes('style')).toContain('width: 100%');
    });

    it('shows hotkey hints on each choice button', () => {
        const wrapper = mountApp();
        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));

        expect(buttons[0].text()).toContain('(1)');
        expect(buttons[1].text()).toContain('(2)');
    });

    it('pressing "1" chooses the left image, "2" chooses the right image', async () => {
        axios.post.mockResolvedValue({ data: baseState() });
        const wrapper = mountApp();
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: true,
        });

        vi.clearAllMocks();
        axios.post.mockResolvedValue({ data: baseState() });
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '2' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: false,
        });
    });

    it('does not submit a vote until both images have finished loading', async () => {
        const wrapper = mountApp();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();
        expect(axios.post).not.toHaveBeenCalled();

        // Only the first image has loaded so far — still blocked.
        await wrapper.findAll('img')[0].trigger('load');
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();
        expect(axios.post).not.toHaveBeenCalled();

        axios.post.mockResolvedValueOnce({ data: baseState() });
        await wrapper.findAll('img')[1].trigger('load');
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: true,
        });
    });

    it('keeps the "This one is better" button disabled while the sibling image is still loading', async () => {
        const wrapper = mountApp();
        const buttons = () => wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));

        expect(buttons()[0].attributes('disabled')).toBeDefined();
        expect(buttons()[1].attributes('disabled')).toBeDefined();

        // Only the first image has finished loading — its button must stay
        // disabled too, since voting for it is still a no-op until the second
        // image also loads (readyToVote), not just its own image.
        await wrapper.findAll('img')[0].trigger('load');
        expect(buttons()[0].attributes('disabled')).toBeDefined();
        expect(buttons()[1].attributes('disabled')).toBeDefined();

        await wrapper.findAll('img')[1].trigger('load');
        expect(buttons()[0].attributes('disabled')).toBeUndefined();
        expect(buttons()[1].attributes('disabled')).toBeUndefined();
    });

    it('requires the new pair\'s images to load again before another vote is accepted', async () => {
        const nextState = baseState({
            file1: 'c.jpg',
            file2: 'd.jpg',
            file1Url: '/folders/42/image/c.jpg',
            file2Url: '/folders/42/image/d.jpg',
        });
        axios.post.mockResolvedValueOnce({ data: nextState });

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(wrapper.get('img').attributes('src')).toBe('/folders/42/image/c.jpg');

        vi.clearAllMocks();
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).not.toHaveBeenCalled();
    });

    it('ignores the "1"/"2" hotkeys once sorting is done (nothing pending to choose)', async () => {
        mountApp(baseState({ exitSorting: false, file1: null, file2: null }));

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).not.toHaveBeenCalled();
    });

    it('still lets "1"/"2" choose from within the comparison preview', async () => {
        axios.post.mockResolvedValue({ data: baseState() });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click'); // opens the preview on file1 (index 0)

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '2' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: false,
        });
    });

    it('shows "Sorting done" and hides the comparison when nothing is pending', () => {
        const wrapper = mountApp(baseState({ exitSorting: false, file1: null, file2: null }));

        expect(wrapper.text()).toContain('Sorting done');
        expect(wrapper.findAll('img')).toHaveLength(0);
    });

    it('offers a "Keep refining ratings" button once sorting is done, if a refinement pair exists', () => {
        const wrapper = mountApp(baseState({
            exitSorting: false, file1: null, file2: null,
            refinementFile1: 'c.jpg', refinementFile2: 'd.jpg',
            refinementFile1Url: '/folders/42/image/c.jpg', refinementFile2Url: '/folders/42/image/d.jpg',
        }));

        const button = wrapper.findAll('button').find((b) => b.text() === 'Keep refining ratings');
        expect(button.attributes('disabled')).toBeUndefined();
    });

    it('disables "Keep refining ratings" once every close pair has already been compared', () => {
        const wrapper = mountApp(baseState({ exitSorting: false, file1: null, file2: null }));

        const button = wrapper.findAll('button').find((b) => b.text() === 'Keep refining ratings');
        expect(button.attributes('disabled')).toBeDefined();
        expect(wrapper.text()).toContain('nothing more to refine');
    });

    it('shows the refinement pair and votes for it by button or hotkey once refining is turned on', async () => {
        const nextState = baseState({
            exitSorting: false, file1: null, file2: null,
            refinementFile1: 'e.jpg', refinementFile2: 'f.jpg',
            refinementFile1Url: '/folders/42/image/e.jpg', refinementFile2Url: '/folders/42/image/f.jpg',
        });
        axios.post.mockResolvedValueOnce({ data: nextState });

        const wrapper = mountApp(baseState({
            exitSorting: false, file1: null, file2: null,
            refinementFile1: 'c.jpg', refinementFile2: 'd.jpg',
            refinementFile1Url: '/folders/42/image/c.jpg', refinementFile2Url: '/folders/42/image/d.jpg',
        }));

        await wrapper.findAll('button').find((b) => b.text() === 'Keep refining ratings').trigger('click');

        expect(wrapper.get('img').attributes('src')).toBe('/folders/42/image/c.jpg');
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '2' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/refine-order', {
            file1: 'c.jpg',
            file2: 'd.jpg',
            isGreater: false,
        });
        expect(wrapper.get('img').attributes('src')).toBe('/folders/42/image/e.jpg');
    });

    it('shows a "nothing more to refine" message once refinement pairs run out while actively refining', async () => {
        const doneState = baseState({ exitSorting: false, file1: null, file2: null });
        axios.post.mockResolvedValueOnce({ data: doneState });

        const wrapper = mountApp(baseState({
            exitSorting: false, file1: null, file2: null,
            refinementFile1: 'c.jpg', refinementFile2: 'd.jpg',
            refinementFile1Url: '/folders/42/image/c.jpg', refinementFile2Url: '/folders/42/image/d.jpg',
        }));
        await wrapper.findAll('button').find((b) => b.text() === 'Keep refining ratings').trigger('click');
        await loadAllImages(wrapper);

        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));
        await buttons[0].trigger('click');
        await flushPromises();

        expect(wrapper.find('img').exists()).toBe(false);
        expect(wrapper.text()).toContain('nothing more to refine');
    });

    it('ignores the "1"/"2" hotkeys once sorting is done unless refining ratings is active', async () => {
        mountApp(baseState({
            exitSorting: false, file1: null, file2: null,
            refinementFile1: 'c.jpg', refinementFile2: 'd.jpg',
            refinementFile1Url: '/folders/42/image/c.jpg', refinementFile2Url: '/folders/42/image/d.jpg',
        }));

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).not.toHaveBeenCalled();
    });

    it('shows the slideshow button above the ranking list', () => {
        const wrapper = mountApp();

        expect(wrapper.text()).toContain('View slideshow (2 images)');
        expect(wrapper.find('ol').exists()).toBe(true);
    });

    it('color-codes ranking list links by whether the file has been placed', () => {
        const wrapper = mountApp(baseState({ placedFilenames: ['b.jpg'] }));
        const links = wrapper.findAll('ol button');

        const aLink = links.find((a) => a.text() === 'a.jpg');
        const bLink = links.find((a) => a.text() === 'b.jpg');

        expect(aLink.classes()).toContain('text-amber-400/90');
        expect(bLink.classes()).toContain('text-green-400');
    });

    it('applies the same placed/not-yet-placed coloring after switching to the Elo list', async () => {
        const wrapper = mountApp(baseState({ placedFilenames: ['b.jpg'] }));

        await wrapper.findAll('button').find((b) => b.text() === 'Rating order').trigger('click');

        const links = wrapper.findAll('ol button');
        const aLink = links.find((a) => a.text() === 'a.jpg');
        const bLink = links.find((a) => a.text() === 'b.jpg');

        expect(aLink.classes()).toContain('text-amber-400/90');
        expect(bLink.classes()).toContain('text-green-400');
    });

    it('opens the slideshow at the clicked entry when clicking a ranking list item', async () => {
        const wrapper = mountApp();

        const links = wrapper.findAll('ol button');
        await links.find((b) => b.text() === 'b.jpg').trigger('click');

        const slideshow = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(slideshow.get('img').attributes('src')).toBe('/folders/42/image/b.jpg');
        expect(slideshow.text()).toContain('2 / 2');
    });

    it('opens the slideshow starting from the strict (deterministic) ranking by default', async () => {
        const wrapper = mountApp();

        await wrapper.findAll('button').find((b) => b.text().startsWith('View slideshow')).trigger('click');

        const slideshow = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(slideshow.get('img').attributes('src')).toBe('/folders/42/image/a.jpg');
        expect(slideshow.text()).toContain('1 / 2');
    });

    it('opens the slideshow from the Elo ranking once toggled', async () => {
        const wrapper = mountApp();

        await wrapper.findAll('button').find((b) => b.text() === 'Rating order').trigger('click');
        await wrapper.findAll('button').find((b) => b.text().startsWith('View slideshow')).trigger('click');

        const slideshow = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(slideshow.get('img').attributes('src')).toBe('/folders/42/image/b.jpg');
    });

    it('closes the slideshow via its close button', async () => {
        const wrapper = mountApp();
        await wrapper.findAll('button').find((b) => b.text().startsWith('View slideshow')).trigger('click');

        await wrapper.get('[aria-label="Close"]').trigger('click');

        expect(wrapper.find('[data-testid="ranking-slideshow"]').exists()).toBe(false);
    });

    it('ignores the "1"/"2" hotkeys while the slideshow is open', async () => {
        const wrapper = mountApp();
        await wrapper.findAll('button').find((b) => b.text().startsWith('View slideshow')).trigger('click');

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).not.toHaveBeenCalled();
    });

    it('posts the choice to the folder-scoped endpoint and updates the view from the response', async () => {
        const nextState = baseState({
            file1: 'c.jpg',
            file2: 'd.jpg',
            file1Url: '/folders/42/image/c.jpg',
            file2Url: '/folders/42/image/d.jpg',
            comparisons: 4,
        });
        axios.post.mockResolvedValueOnce({ data: nextState });

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));
        await buttons[0].trigger('click');
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: true,
        });
        expect(wrapper.text()).toContain('4 of 5 comparisons done');
        expect(wrapper.get('img').attributes('src')).toBe('/folders/42/image/c.jpg');
    });

    it('sends isGreater: false when the second image is chosen', async () => {
        axios.post.mockResolvedValueOnce({ data: baseState() });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));

        await buttons[1].trigger('click');
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: false,
        });
    });

    it('cancels the last choice on the folder-scoped endpoint and updates the view', async () => {
        const nextState = baseState({ placedFilenames: [] });
        axios.post.mockResolvedValueOnce({ data: nextState });

        const wrapper = mountApp();
        await wrapper.findAll('button').find((b) => b.text() === 'Cancel last choice').trigger('click');
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/cancel');
        expect(wrapper.text()).toContain('Placed: 0 / 2');
    });

    it('shows an error message when the request fails, and re-enables the buttons', async () => {
        axios.post.mockRejectedValueOnce(new Error('network down'));

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));
        await buttons[0].trigger('click');
        await flushPromises();

        expect(wrapper.get('[role="alert"]').text()).toMatch(/went wrong/i);
        expect(
            wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'))[0].attributes('disabled')
        ).toBeUndefined();
    });

    it('silently applies fresh state on a 409 (stale pending pair) instead of showing an error', async () => {
        const freshState = baseState({ file1: 'c.jpg', file2: 'd.jpg', comparisons: 9 });
        const conflict = new Error('conflict');
        conflict.response = { status: 409, data: freshState };
        axios.post.mockRejectedValueOnce(conflict);

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));
        await buttons[0].trigger('click');
        await flushPromises();

        expect(wrapper.find('[role="alert"]').exists()).toBe(false);
        expect(wrapper.text()).toContain('9 of 5 comparisons done');
    });

    it('disables the choice buttons while a request is in flight', async () => {
        let resolveRequest;
        axios.post.mockReturnValueOnce(new Promise((resolve) => { resolveRequest = resolve; }));

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const buttons = wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'));
        await buttons[0].trigger('click');

        expect(
            wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'))[0].attributes('disabled')
        ).toBeDefined();

        resolveRequest({ data: baseState() });
        await flushPromises();

        expect(
            wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'))[0].attributes('disabled')
        ).toBeUndefined();
    });

    it('opens the comparison preview at the matching index when an image is clicked, and closes it', async () => {
        const wrapper = mountApp();
        const images = wrapper.findAll('img');

        await images[1].trigger('click'); // the right/file2 card

        const preview = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(preview.get('img').attributes('src')).toBe('/folders/42/image/b.jpg');
        expect(preview.text()).toContain('2 / 2');

        await preview.get('[aria-label="Close"]').trigger('click');
        expect(wrapper.find('[data-testid="ranking-slideshow"]').exists()).toBe(false);
    });

    it('navigates within the comparison preview via arrow keys and click zones', async () => {
        const wrapper = mountApp();
        await wrapper.get('img').trigger('click'); // opens at index 0 (file1)

        let preview = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(preview.get('img').attributes('src')).toBe('/folders/42/image/a.jpg');

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }));
        await wrapper.vm.$nextTick();
        preview = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(preview.get('img').attributes('src')).toBe('/folders/42/image/b.jpg');

        await preview.get('[aria-label="Previous image"]').trigger('click');
        expect(wrapper.get('[data-testid="ranking-slideshow"]').get('img').attributes('src')).toBe('/folders/42/image/a.jpg');
    });

    it('shows a "Choose this image" button in the comparison preview', async () => {
        const wrapper = mountApp();
        await wrapper.get('img').trigger('click');

        expect(wrapper.get('[data-testid="ranking-slideshow"]').text()).toContain('Choose this image');
    });

    it('choosing via the preview button votes for whichever image is currently displayed', async () => {
        axios.post.mockResolvedValueOnce({ data: baseState() });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click'); // index 0 = file1

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' })); // now showing file2
        await wrapper.vm.$nextTick();

        const preview = wrapper.get('[data-testid="ranking-slideshow"]');
        await loadAllImages(wrapper);
        await preview.findAll('button').find((b) => b.text() === 'Choose this image').trigger('click');
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: false,
        });
    });

    it('pressing Space chooses the currently displayed image in the preview', async () => {
        axios.post.mockResolvedValueOnce({ data: baseState() });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click'); // index 0 = file1
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: true,
        });
    });

    it('keeps the preview open and loads the next pair after choosing from within it', async () => {
        const nextState = baseState({
            file1: 'c.jpg',
            file2: 'd.jpg',
            file1Url: '/folders/42/image/c.jpg',
            file2Url: '/folders/42/image/d.jpg',
        });
        axios.post.mockResolvedValueOnce({ data: nextState });

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click');
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await flushPromises();

        const preview = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(preview.get('img').attributes('src')).toBe('/folders/42/image/c.jpg');
    });

    it('swaps the pair so slot 1 always shows a genuinely new image, even if the server\'s new file1 is the one just chosen', async () => {
        // SortService's candidate (file1) commonly persists unchanged across a
        // vote, now paired with a fresh pivot as file2 — if the preview naively
        // kept showing slot 0, it would look like nothing happened.
        axios.post.mockResolvedValueOnce({
            data: baseState({
                file1: 'a.jpg', // same file the user is about to choose
                file2: 'z.jpg', // fresh pivot
                file1Url: '/folders/42/image/a.jpg',
                file2Url: '/folders/42/image/z.jpg',
            }),
        });

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click'); // opens on file1 = 'a.jpg'
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' })); // choose 'a.jpg'
        await flushPromises();

        const preview = wrapper.get('[data-testid="ranking-slideshow"]');
        // Slot 1 ("1 / 2") shows the fresh file (z.jpg) — even though on the
        // server it's actually file2 — not the unchanged-looking 'a.jpg'.
        expect(preview.get('img').attributes('src')).toBe('/folders/42/image/z.jpg');
        expect(preview.text()).toContain('1 / 2');
    });

    it('maps a preview selection to the correct file after the pair has been swapped', async () => {
        axios.post.mockResolvedValueOnce({
            data: baseState({
                file1: 'a.jpg',
                file2: 'z.jpg',
                file1Url: '/folders/42/image/a.jpg',
                file2Url: '/folders/42/image/z.jpg',
            }),
        });

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click');
        await loadAllImages(wrapper);
        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await flushPromises();

        // Preview is now swapped: slot 0 displays 'z.jpg', which is actually file2.
        const preview = wrapper.get('[data-testid="ranking-slideshow"]');
        expect(preview.get('img').attributes('src')).toBe('/folders/42/image/z.jpg');
        await loadAllImages(wrapper);

        axios.post.mockResolvedValueOnce({ data: baseState() });
        await preview.findAll('button').find((b) => b.text() === 'Choose this image').trigger('click');
        await flushPromises();

        // Choosing "this image" (displayed slot 0) must vote for z.jpg — i.e.
        // isGreater: false, since z.jpg is file2, not file1.
        expect(axios.post).toHaveBeenLastCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'z.jpg',
            isGreater: false,
        });
    });

    it('closes the preview automatically if choosing from it finishes the sort', async () => {
        const doneState = baseState({ exitSorting: false, file1: null, file2: null });
        axios.post.mockResolvedValueOnce({ data: doneState });

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click');
        await loadAllImages(wrapper);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await flushPromises();

        expect(wrapper.find('[data-testid="ranking-slideshow"]').exists()).toBe(false);
    });

    it('does not allow choosing an image once sorting is already done', async () => {
        const wrapper = mountApp(baseState({ exitSorting: false }));

        // No "This one is better" buttons to click; guard is exercised via choose().
        expect(wrapper.findAll('button').filter((b) => b.text().startsWith('This one is better'))).toHaveLength(0);
    });
});

// These simulate the "other window" with a raw BroadcastChannel opened
// directly in the test, rather than mounting a second SortApp — jsdom only
// has one `document`, so two mounted instances would both react to the same
// dispatched keydown, which doesn't reflect two separate real browser
// windows each with their own document/focus.
describe('SortApp dual-monitor mode', () => {
    afterEach(() => {
        window.history.pushState({}, '', '/');
        // dualModeActive/displayWindowConnected are persisted to
        // sessionStorage, which (like `document`) is a single jsdom global
        // shared across every test in this file — clear it so one test's
        // dual-mode state can't leak into the next test's fresh mount.
        sessionStorage.clear();
    });

    it('renders a fullscreen display of file2 (not the normal UI) when loaded with ?monitor=2', () => {
        window.history.pushState({}, '', '/?monitor=2');
        const wrapper = mountApp();

        const display = wrapper.get('[data-testid="display-window"]');
        expect(display.get('img').attributes('src')).toBe('/folders/42/image/b.jpg');
        expect(wrapper.find('header').exists()).toBe(false);
    });

    it('shows a waiting message in the display window when nothing is pending', () => {
        window.history.pushState({}, '', '/?monitor=2');
        const wrapper = mountApp(baseState({ exitSorting: false, file1: null, file2: null, file1Url: null, file2Url: null }));

        expect(wrapper.get('[data-testid="display-window"]').text()).toContain('Waiting for the next pair');
        expect(wrapper.find('img').exists()).toBe(false);
    });

    it('shows a loading indicator until its own image has loaded, then reports back to the controller', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        const received = [];
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => received.push(e.data));

        const wrapper = mountApp();
        expect(wrapper.find('[data-testid="display-loading"]').exists()).toBe(true);

        await wrapper.get('img').trigger('load');
        await channelTick();

        expect(wrapper.find('[data-testid="display-loading"]').exists()).toBe(false);
        expect(received).toContainEqual({ type: 'image-loaded', url: '/folders/42/image/b.jpg' });
        probe.close();
    });

    it('shows the loading indicator again once a fresh file2 arrives from the controller', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        const probe = new BroadcastChannel('image-sorter-folder-42');

        const wrapper = mountApp();
        await wrapper.get('img').trigger('load');
        expect(wrapper.find('[data-testid="display-loading"]').exists()).toBe(false);

        probe.postMessage({
            type: 'state',
            file1: 'a.jpg',
            file2: 'fresh.jpg',
            file1Url: '/folders/42/image/a.jpg',
            file2Url: '/folders/42/image/fresh.jpg',
            exitSorting: true,
        });
        await channelTick();
        await wrapper.vm.$nextTick();

        expect(wrapper.find('[data-testid="display-loading"]').exists()).toBe(true);
        probe.close();
    });

    it('asks for the current state on mount and applies the controller\'s reply', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        const requests = [];
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => requests.push(e.data));

        const wrapper = mountApp(baseState({ file2: 'stale.jpg', file2Url: '/folders/42/image/stale.jpg' }));
        await channelTick();
        expect(requests).toEqual([{ type: 'request-state' }]);

        probe.postMessage({
            type: 'state',
            file1: 'a.jpg',
            file2: 'fresh.jpg',
            file1Url: '/folders/42/image/a.jpg',
            file2Url: '/folders/42/image/fresh.jpg',
            exitSorting: true,
        });
        await channelTick();
        await wrapper.vm.$nextTick();

        expect(wrapper.get('[data-testid="display-window"]').get('img').attributes('src')).toBe('/folders/42/image/fresh.jpg');
        probe.close();
    });

    it('relays "1"/"2" as a choose message instead of voting locally, since it has no state of its own', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        const received = [];
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => received.push(e.data));

        mountApp();
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '2' }));
        await channelTick();

        expect(axios.post).not.toHaveBeenCalled();
        expect(received).toContainEqual({ type: 'choose', isGreater: false });
        probe.close();
    });

    it('broadcasts fresh state after every vote, for any attached display window to pick up', async () => {
        axios.post.mockResolvedValueOnce({
            data: baseState({
                file1: 'c.jpg', file2: 'd.jpg', file1Url: '/folders/42/image/c.jpg', file2Url: '/folders/42/image/d.jpg',
            }),
        });
        const received = [];
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => received.push(e.data));

        const wrapper = mountApp();
        await loadAllImages(wrapper);
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();
        await channelTick();

        expect(received).toContainEqual({
            type: 'state',
            file1: 'c.jpg',
            file2: 'd.jpg',
            file1Url: '/folders/42/image/c.jpg',
            file2Url: '/folders/42/image/d.jpg',
            exitSorting: true,
        });
        probe.close();
    });

    it('votes on behalf of a display window\'s "choose" message, as if pressed locally', async () => {
        axios.post.mockResolvedValueOnce({ data: baseState() });
        const wrapper = mountApp();
        await loadAllImages(wrapper);

        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'choose', isGreater: false });
        await channelTick();
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: false,
        });
        probe.close();
    });

    it('switches the controller to a single-card layout once a display window announces itself', async () => {
        const wrapper = mountApp();

        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();

        expect(wrapper.findAll('img')).toHaveLength(1);
        expect(wrapper.text()).toContain('second-monitor display window');
        probe.close();
    });

    it('blocks voting until the display window confirms it has finished loading file2 — the reported bug', async () => {
        // Regression: a vote was previously accepted (and sent for the wrong
        // pair) if the controller's own file1 card had loaded but the
        // separate display window on the other monitor was still showing its
        // old image. The controller has no way to see that window's pixels,
        // so it must wait for an explicit confirmation over the channel.
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();

        // file1's own card has loaded, but nothing has confirmed file2 yet.
        await wrapper.get('img').trigger('load');
        expect(wrapper.text()).toContain('Waiting for both screens to finish loading');

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();
        expect(axios.post).not.toHaveBeenCalled();

        // A stale confirmation (for an old/mismatched url) still doesn't count.
        probe.postMessage({ type: 'image-loaded', url: '/folders/42/image/stale.jpg' });
        await channelTick();
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();
        expect(axios.post).not.toHaveBeenCalled();

        // The display window finally confirms the *current* file2.
        axios.post.mockResolvedValueOnce({ data: baseState() });
        probe.postMessage({ type: 'image-loaded', url: '/folders/42/image/b.jpg' });
        await channelTick();
        await wrapper.vm.$nextTick();
        expect(wrapper.text()).not.toContain('Waiting for both screens to finish loading');

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' }));
        await flushPromises();

        expect(axios.post).toHaveBeenCalledWith('/folders/42/sort-order', {
            file1: 'a.jpg',
            file2: 'b.jpg',
            isGreater: true,
        });
        probe.close();
    });

    it('offers to resume (not reopen) dual-monitor mode after exiting it, while the display window is still connected', async () => {
        const wrapper = mountApp();

        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();

        await wrapper.findAll('button').find((b) => b.text() === 'Exit dual-monitor mode').trigger('click');

        // Back to the two-card layout, but the header button should now offer
        // to resume rather than open a window that's already open.
        expect(wrapper.findAll('img')).toHaveLength(2);
        const resumeButton = wrapper.findAll('button').find((b) => b.text() === 'Resume dual-monitor mode');
        expect(resumeButton).toBeTruthy();
        expect(wrapper.findAll('button').find((b) => b.text() === 'Open second-monitor display')).toBeFalsy();

        const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
        await resumeButton.trigger('click');

        expect(openSpy).not.toHaveBeenCalled();
        expect(wrapper.findAll('img')).toHaveLength(1);
        openSpy.mockRestore();
        probe.close();
    });

    it('falls back to "Open second-monitor display" once the display window reports closing', async () => {
        const wrapper = mountApp();

        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();

        probe.postMessage({ type: 'display-closed' });
        await channelTick();
        await wrapper.vm.$nextTick();

        expect(wrapper.findAll('img')).toHaveLength(2); // back to the normal two-card layout
        expect(wrapper.findAll('button').find((b) => b.text() === 'Open second-monitor display')).toBeTruthy();
        expect(wrapper.findAll('button').find((b) => b.text() === 'Resume dual-monitor mode')).toBeFalsy();
        probe.close();
    });

    it('persists connected/active dual-mode state to sessionStorage as it changes', async () => {
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');

        probe.postMessage({ type: 'request-state' });
        await channelTick();
        expect(JSON.parse(sessionStorage.getItem('image-sorter-dual-mode-42'))).toEqual({
            connected: true, active: true,
        });

        await wrapper.findAll('button').find((b) => b.text() === 'Exit dual-monitor mode').trigger('click');
        expect(JSON.parse(sessionStorage.getItem('image-sorter-dual-mode-42'))).toEqual({
            connected: true, active: false,
        });
        probe.close();
    });

    it('restores dual mode on mount from sessionStorage, confirmed live via a ping/pong', async () => {
        sessionStorage.setItem('image-sorter-dual-mode-42', JSON.stringify({ connected: true, active: true }));
        const pings = [];
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => { if (e.data.type === 'ping') pings.push(e.data); });

        const wrapper = mountApp();
        await wrapper.vm.$nextTick();

        // Optimistically restored immediately, before any reply arrives.
        expect(wrapper.findAll('img')).toHaveLength(1);

        await channelTick();
        expect(pings).toHaveLength(1);

        probe.postMessage({ type: 'pong' });
        await channelTick();
        await wrapper.vm.$nextTick();

        // Still resumed, and now confirmed rather than merely assumed.
        expect(wrapper.findAll('img')).toHaveLength(1);
        probe.close();
    });

    it('restores the exited (not active) state from sessionStorage rather than always resuming dual mode', async () => {
        sessionStorage.setItem('image-sorter-dual-mode-42', JSON.stringify({ connected: true, active: false }));
        const probe = new BroadcastChannel('image-sorter-folder-42');

        const wrapper = mountApp();
        await channelTick();
        probe.postMessage({ type: 'pong' });
        await channelTick();
        await wrapper.vm.$nextTick();

        // Connected, but not re-entered into the single-card layout — matches
        // what was saved (the user had exited before refreshing).
        expect(wrapper.findAll('img')).toHaveLength(2);
        expect(wrapper.findAll('button').find((b) => b.text() === 'Resume dual-monitor mode')).toBeTruthy();
        probe.close();
    });

    it('falls back to the normal layout if no display window answers the ping in time', async () => {
        sessionStorage.setItem('image-sorter-dual-mode-42', JSON.stringify({ connected: true, active: true }));

        const wrapper = mountApp();
        await wrapper.vm.$nextTick();
        expect(wrapper.findAll('img')).toHaveLength(1); // optimistic restore

        // Nothing replies to the ping — no display window is actually there.
        await new Promise((resolve) => setTimeout(resolve, 1600));
        await wrapper.vm.$nextTick();

        expect(wrapper.findAll('img')).toHaveLength(2);
        expect(wrapper.findAll('button').find((b) => b.text() === 'Open second-monitor display')).toBeTruthy();
    }, 3000);

    it('tells the controller it is closing via beforeunload, from the display window', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        const received = [];
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => received.push(e.data));

        mountApp();
        window.dispatchEvent(new Event('beforeunload'));
        await channelTick();

        expect(received).toContainEqual({ type: 'display-closed' });
        probe.close();
    });

    it('requests real fullscreen and expands to the big single-image view when "f" is pressed in dual mode', async () => {
        document.documentElement.requestFullscreen = vi.fn().mockResolvedValue(undefined);
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        const received = [];
        probe.addEventListener('message', (e) => received.push(e.data));
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();
        received.length = 0; // ignore the state broadcast from entering dual mode

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f' }));
        await channelTick();
        await wrapper.vm.$nextTick();

        expect(document.documentElement.requestFullscreen).toHaveBeenCalled();
        expect(wrapper.find('[data-testid="controller-fullscreen"]').exists()).toBe(true);
        expect(received).toContainEqual({ type: 'fullscreen', entering: true });
        delete document.documentElement.requestFullscreen;
        probe.close();
    });

    it('ignores "f" while not in dual mode', async () => {
        document.documentElement.requestFullscreen = vi.fn().mockResolvedValue(undefined);
        mountApp();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f' }));
        await flushPromises();

        expect(document.documentElement.requestFullscreen).not.toHaveBeenCalled();
        delete document.documentElement.requestFullscreen;
    });

    it('requests fullscreen locally when "f" is pressed in the display window', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        document.documentElement.requestFullscreen = vi.fn().mockResolvedValue(undefined);
        mountApp();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F' }));
        await flushPromises();

        expect(document.documentElement.requestFullscreen).toHaveBeenCalled();
        delete document.documentElement.requestFullscreen;
    });

    it('attempts fullscreen on the display window when the controller broadcasts a fullscreen request', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        document.documentElement.requestFullscreen = vi.fn().mockResolvedValue(undefined);
        mountApp();

        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'fullscreen', entering: true });
        await channelTick();

        expect(document.documentElement.requestFullscreen).toHaveBeenCalled();
        delete document.documentElement.requestFullscreen;
        probe.close();
    });

    it('does not exit a window that is already fullscreen when the other window catches up and broadcasts entering', async () => {
        window.history.pushState({}, '', '/?monitor=2');
        document.documentElement.requestFullscreen = vi.fn().mockResolvedValue(undefined);
        document.exitFullscreen = vi.fn().mockResolvedValue(undefined);
        stubFullscreenElement(document.documentElement);
        mountApp();

        // Simulate the controller's own earlier "f" press having succeeded
        // here first (this window is already fullscreen), then the controller
        // catching up after a click gives it a fresh gesture and broadcasting
        // its own "entering" — this window should stay fullscreen, not toggle
        // off.
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'fullscreen', entering: true });
        await channelTick();

        expect(document.exitFullscreen).not.toHaveBeenCalled();
        delete document.documentElement.requestFullscreen;
        delete document.exitFullscreen;
        stubFullscreenElement(null);
        probe.close();
    });

    it('opens a named window pointed at the same route with ?monitor=2', async () => {
        const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
        const wrapper = mountApp();

        await wrapper.findAll('button').find((b) => b.text() === 'Open second-monitor display').trigger('click');

        expect(openSpy).toHaveBeenCalledWith(
            expect.stringContaining('monitor=2'),
            'image-sorter-display-42',
            'noopener',
        );
        openSpy.mockRestore();
    });

    it('fullscreens a bare copy of file1 when its card is clicked in dual mode, with no filename or choose button', async () => {
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' }); // enters dual mode
        await channelTick();
        await wrapper.vm.$nextTick();

        await wrapper.get('img').trigger('click');

        const fullscreen = wrapper.get('[data-testid="controller-fullscreen"]');
        expect(fullscreen.get('img').attributes('src')).toBe('/folders/42/image/a.jpg');
        expect(fullscreen.text()).not.toContain('a.jpg');
        expect(fullscreen.text()).not.toContain('Choose this image');
        expect(wrapper.find('[data-testid="ranking-slideshow"]').exists()).toBe(false);
        probe.close();
    });

    it('shows a loading spinner on the fullscreen overlay until file1 finishes loading, then hides it', async () => {
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' }); // enters dual mode
        await channelTick();
        await wrapper.vm.$nextTick();

        await wrapper.get('img').trigger('click');

        const fullscreen = wrapper.get('[data-testid="controller-fullscreen"]');
        expect(fullscreen.find('[data-testid="fullscreen-loading"]').exists()).toBe(true);

        await fullscreen.get('img').trigger('load');

        expect(wrapper.find('[data-testid="fullscreen-loading"]').exists()).toBe(false);
        probe.close();
    });

    it('closes the controller fullscreen view on click or Escape', async () => {
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();
        await wrapper.get('img').trigger('click');

        await wrapper.get('[data-testid="controller-fullscreen"]').trigger('click');
        expect(wrapper.find('[data-testid="controller-fullscreen"]').exists()).toBe(false);

        await wrapper.get('img').trigger('click');
        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
        await wrapper.vm.$nextTick();
        expect(wrapper.find('[data-testid="controller-fullscreen"]').exists()).toBe(false);
        probe.close();
    });

    it('does not close the overlay via click while genuinely fullscreen — only Escape or "f" (which exits) do', async () => {
        document.documentElement.requestFullscreen = vi.fn().mockResolvedValue(undefined);
        document.exitFullscreen = vi.fn().mockResolvedValue(undefined);
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f' })); // enters fullscreen + big view
        await channelTick();
        // jsdom doesn't fire fullscreenchange just because requestFullscreen()
        // was called (it's mocked, not a real implementation) — simulate the
        // browser finishing the transition.
        stubFullscreenElement(document.documentElement);
        document.dispatchEvent(new Event('fullscreenchange'));
        await wrapper.vm.$nextTick();

        await wrapper.get('[data-testid="controller-fullscreen"]').trigger('click');
        expect(wrapper.find('[data-testid="controller-fullscreen"]').exists()).toBe(true);

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f' })); // toggles off
        await flushPromises();
        expect(document.exitFullscreen).toHaveBeenCalled();

        stubFullscreenElement(null);
        delete document.documentElement.requestFullscreen;
        delete document.exitFullscreen;
        probe.close();
    });

    it('never shows the same image as the display window, even after a vote where file1 persists unchanged', async () => {
        // Regression: the comparison preview's auto-advance swap (see the main
        // SortApp describe block) exists specifically because file1 commonly
        // stays the same across a vote. If the controller's fullscreen reused
        // that preview, this exact case would swap it to show file2 — the same
        // image the separate display window is showing. The bare fullscreen
        // must always track file1 directly, with no swap logic at all.
        axios.post.mockResolvedValueOnce({
            data: baseState({ file1: 'a.jpg', file2: 'z.jpg', file2Url: '/folders/42/image/z.jpg' }),
        });
        const wrapper = mountApp();
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.vm.$nextTick();
        await loadAllImages(wrapper); // file1's own card
        probe.postMessage({ type: 'image-loaded', url: '/folders/42/image/b.jpg' }); // display window confirms file2
        await channelTick();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: '1' })); // votes for file1 = 'a.jpg'
        await flushPromises();
        await wrapper.get('img').trigger('click');

        expect(wrapper.get('[data-testid="controller-fullscreen"]').get('img').attributes('src'))
            .toBe('/folders/42/image/a.jpg');
        probe.close();
    });
});

describe('SortApp order import', () => {
    it('applies the state an order import returns', async () => {
        const wrapper = mountApp();

        wrapper.findComponent({ name: 'OrderImport' }).vm.$emit('imported', baseState({ sorted: ['new.jpg', 'a.jpg'] }));
        await flushPromises();

        expect(wrapper.text()).toContain('new.jpg');
    });

    it('ignores the voting hotkeys while a dropdown has focus', async () => {
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const select = document.createElement('select');
        document.body.appendChild(select);

        select.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true }));

        expect(axios.post).not.toHaveBeenCalled();
        select.remove();
    });
});

describe('SortApp rating goal', () => {
    const GOAL_KEY = 'image-sorter-goal-42';

    function saveGoal(goal) {
        localStorage.setItem(GOAL_KEY, JSON.stringify(goal));
    }

    function press(key) {
        document.dispatchEvent(new KeyboardEvent('keydown', { key }));
    }

    function openProbe(received = []) {
        const probe = new BroadcastChannel('image-sorter-folder-42');
        probe.addEventListener('message', (e) => received.push(e.data));

        return probe;
    }

    afterEach(() => {
        window.history.pushState({}, '', '/');
        localStorage.clear();
        sessionStorage.clear();
    });

    it('counts votes from when the goal is set, and congratulates once it is reached', async () => {
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.findAll('button').find((b) => b.text() === 'Set a goal').trigger('click');
        await wrapper.get('#rating-goal').setValue(1);
        await wrapper.get('[data-testid="goal-control"] form').trigger('submit');
        expect(wrapper.get('[data-testid="goal-control"]').text()).toContain('0 / 1');

        axios.post.mockResolvedValueOnce({ data: baseState({ voteCount: 4 }) });
        press('1');
        await flushPromises();

        expect(wrapper.get('[data-testid="goal-control"]').text()).toContain('1 / 1');
        expect(wrapper.get('[data-testid="goal-banner"]').text()).toContain('Goal reached: 1 rating!');
    });

    it.each(['1', '2', ' '])('still votes with "%s" in the preview while the banner is showing', async (key) => {
        saveGoal({ target: 1, baseline: 3, reached: false });
        axios.post.mockResolvedValue({ data: baseState({ voteCount: 4 }) });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click');
        await loadAllImages(wrapper);
        press('1');
        await flushPromises();
        await loadAllImages(wrapper);

        expect(wrapper.find('[data-testid="ranking-slideshow"]').exists()).toBe(true);
        expect(wrapper.find('[data-testid="goal-banner"]').exists()).toBe(true);
        expect(wrapper.get('[data-testid="goal-progress"]').text()).toContain('1 / 1');
        press(key);
        await flushPromises();

        expect(axios.post).toHaveBeenCalledTimes(2);
    });

    it('still congratulates when the vote that reaches the goal finishes the sort', async () => {
        saveGoal({ target: 1, baseline: 3, reached: false });
        axios.post.mockResolvedValueOnce({
            data: baseState({ exitSorting: false, file1: null, file2: null, voteCount: 4 }),
        });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        await wrapper.get('img').trigger('click');
        press('1');
        await flushPromises();

        expect(wrapper.find('[data-testid="ranking-slideshow"]').exists()).toBe(false);
        expect(wrapper.find('[data-testid="goal-banner"]').exists()).toBe(true);
    });

    it('does not count an imported order', async () => {
        saveGoal({ target: 1, baseline: 3, reached: false });
        const wrapper = mountApp();

        wrapper.findComponent({ name: 'OrderImport' }).vm.$emit('imported', baseState({ comparisons: 50 }));
        await flushPromises();

        expect(wrapper.get('[data-testid="goal-control"]').text()).toContain('0 / 1');
        expect(wrapper.find('[data-testid="goal-banner"]').exists()).toBe(false);
    });

    it('shows progress only over the full-screen views', async () => {
        saveGoal({ target: 10, baseline: 1, reached: false });
        const wrapper = mountApp();
        expect(wrapper.find('[data-testid="goal-progress"]').exists()).toBe(false);

        const probe = openProbe();
        probe.postMessage({ type: 'request-state' });
        await channelTick();
        await wrapper.get('img').trigger('click');

        expect(wrapper.find('[data-testid="controller-fullscreen"]').exists()).toBe(true);
        expect(wrapper.get('[data-testid="goal-progress"]').text()).toBe('2 / 10');
        probe.close();
    });

    it('tells the display window to congratulate only as the goal is reached, not when it opens later', async () => {
        saveGoal({ target: 1, baseline: 3, reached: false });
        axios.post.mockResolvedValueOnce({ data: baseState({ voteCount: 4 }) });
        const wrapper = mountApp();
        await loadAllImages(wrapper);
        const received = [];
        const probe = openProbe(received);
        press('1');
        await flushPromises();
        await channelTick();
        const goal = { target: 1, done: 1, reached: true };
        expect(received).toContainEqual({ type: 'goal', goal, celebrate: true });

        received.length = 0;
        probe.postMessage({ type: 'request-state' });
        await channelTick();

        expect(received.filter((message) => message.type === 'goal')).toEqual([{ type: 'goal', goal, celebrate: false }]);
        probe.close();
    });

    it('shows the controller\'s goal and banner on the display window, ignoring its own storage', async () => {
        saveGoal({ target: 5, baseline: 0, reached: false });
        window.history.pushState({}, '', '/?monitor=2');
        const wrapper = mountApp();
        const probe = openProbe();
        expect(wrapper.find('[data-testid="goal-progress"]').exists()).toBe(false);

        probe.postMessage({ type: 'goal', goal: { target: 10, done: 9, reached: false }, celebrate: false });
        await channelTick();
        expect(wrapper.get('[data-testid="goal-progress"]').text()).toBe('9 / 10');
        expect(wrapper.find('[data-testid="goal-banner"]').exists()).toBe(false);

        probe.postMessage({ type: 'goal', goal: { target: 10, done: 10, reached: true }, celebrate: true });
        await channelTick();
        expect(wrapper.get('[data-testid="goal-banner"]').text()).toContain('10 ratings');

        probe.postMessage({ type: 'goal', goal: null, celebrate: false });
        await channelTick();
        expect(wrapper.find('[data-testid="goal-progress"]').exists()).toBe(false);
        probe.close();
    });
});
