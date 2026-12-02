import { afterEach, describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import RankingSlideshow from './RankingSlideshow.vue';

const IMAGES = [
    { filename: 'a.jpg', url: '/folders/1/image/a.jpg' },
    { filename: 'b.jpg', url: '/folders/1/image/b.jpg' },
    { filename: 'c.jpg', url: '/folders/1/image/c.jpg' },
];

// Registers a document-level keydown listener, so mounted instances must be
// unmounted between tests (see SortApp.test.js for the same pattern/reason).
let mountedWrapper;

function mountSlideshow(props = {}) {
    mountedWrapper = mount(RankingSlideshow, {
        attachTo: document.body,
        props: { images: IMAGES, ...props },
    });

    return mountedWrapper;
}

afterEach(() => {
    mountedWrapper?.unmount();
    mountedWrapper = null;
});

describe('RankingSlideshow', () => {
    it('shows the first image and its sort number by default', () => {
        const wrapper = mountSlideshow();

        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/a.jpg');
        expect(wrapper.get('img').attributes('alt')).toBe('a.jpg');
        expect(wrapper.text()).toContain('1 / 3');
        expect(wrapper.text()).toContain('a.jpg');
    });

    it('can start from a given index', () => {
        const wrapper = mountSlideshow({ startIndex: 2 });

        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/c.jpg');
        expect(wrapper.text()).toContain('3 / 3');
    });

    it('advances to the next image when the right half is clicked', async () => {
        const wrapper = mountSlideshow();

        await wrapper.get('[aria-label="Next image"]').trigger('click');

        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/b.jpg');
        expect(wrapper.text()).toContain('2 / 3');
    });

    it('goes back to the previous image when the left half is clicked', async () => {
        const wrapper = mountSlideshow({ startIndex: 2 });

        await wrapper.get('[aria-label="Previous image"]').trigger('click');

        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/b.jpg');
        expect(wrapper.text()).toContain('2 / 3');
    });

    it('navigates with the ArrowRight and ArrowLeft keys', async () => {
        const wrapper = mountSlideshow();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }));
        await wrapper.vm.$nextTick();
        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/b.jpg');

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft' }));
        await wrapper.vm.$nextTick();
        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/a.jpg');
    });

    it('does not go past the first or last image', async () => {
        const wrapper = mountSlideshow();

        expect(wrapper.get('[aria-label="Previous image"]').attributes('disabled')).toBeDefined();

        await wrapper.get('[aria-label="Next image"]').trigger('click');
        await wrapper.get('[aria-label="Next image"]').trigger('click');
        await wrapper.get('[aria-label="Next image"]').trigger('click'); // one past the end

        expect(wrapper.get('img').attributes('src')).toBe('/folders/1/image/c.jpg');
        expect(wrapper.get('[aria-label="Next image"]').attributes('disabled')).toBeDefined();
    });

    it('emits "close" on Escape and via the close button', async () => {
        const wrapper = mountSlideshow();

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
        await wrapper.vm.$nextTick();
        expect(wrapper.emitted('close')).toHaveLength(1);

        await wrapper.get('[aria-label="Close"]').trigger('click');
        expect(wrapper.emitted('close')).toHaveLength(2);
    });

    it('stops listening for keys after being unmounted', () => {
        const wrapper = mountSlideshow();
        wrapper.unmount();
        mountedWrapper = null; // already unmounted; don't double-unmount in afterEach

        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }));

        expect(wrapper.emitted('close')).toBeUndefined();
    });

    it('does not show a "Choose this image" action by default', () => {
        const wrapper = mountSlideshow();

        expect(wrapper.text()).not.toContain('Choose this image');
    });

    it('shows a "Choose this image" button when selectable, emitting the current index once the image has loaded', async () => {
        const wrapper = mountSlideshow({ selectable: true, startIndex: 1 });
        await wrapper.get('img').trigger('load');

        await wrapper.findAll('button').find((b) => b.text() === 'Choose this image').trigger('click');

        expect(wrapper.emitted('select')).toEqual([[1]]);
    });

    it('pressing Space emits "select" with the current index when selectable, once the image has loaded', async () => {
        const wrapper = mountSlideshow({ selectable: true });
        await wrapper.get('img').trigger('load');

        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await wrapper.vm.$nextTick();

        expect(wrapper.emitted('select')).toEqual([[0]]);
    });

    it('disables "Choose this image" and ignores Space until the current image has finished loading', async () => {
        const wrapper = mountSlideshow({ selectable: true });

        const button = wrapper.findAll('button').find((b) => b.text() === 'Choose this image');
        expect(button.attributes('disabled')).toBeDefined();
        expect(wrapper.find('[data-testid="slideshow-loading"]').exists()).toBe(true);

        await button.trigger('click');
        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await wrapper.vm.$nextTick();
        expect(wrapper.emitted('select')).toBeUndefined();

        await wrapper.get('img').trigger('load');

        expect(wrapper.findAll('button').find((b) => b.text() === 'Choose this image').attributes('disabled')).toBeUndefined();
        expect(wrapper.find('[data-testid="slideshow-loading"]').exists()).toBe(false);
    });

    it('resets the loading state (and re-requires a load) after navigating to a new image', async () => {
        const wrapper = mountSlideshow({ selectable: true });
        await wrapper.get('img').trigger('load');
        expect(wrapper.findAll('button').find((b) => b.text() === 'Choose this image').attributes('disabled')).toBeUndefined();

        await wrapper.get('[aria-label="Next image"]').trigger('click');

        expect(wrapper.findAll('button').find((b) => b.text() === 'Choose this image').attributes('disabled')).toBeDefined();
        expect(wrapper.find('[data-testid="slideshow-loading"]').exists()).toBe(true);
    });

    it('ignores Space when not selectable', async () => {
        const wrapper = mountSlideshow({ selectable: false });

        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await wrapper.vm.$nextTick();

        expect(wrapper.emitted('select')).toBeUndefined();
    });

    it('disables the "Choose this image" button and ignores Space while disabled', async () => {
        const wrapper = mountSlideshow({ selectable: true, disabled: true });

        const button = wrapper.findAll('button').find((b) => b.text() === 'Choose this image');
        expect(button.attributes('disabled')).toBeDefined();

        await button.trigger('click');
        document.dispatchEvent(new KeyboardEvent('keydown', { key: ' ' }));
        await wrapper.vm.$nextTick();

        expect(wrapper.emitted('select')).toBeUndefined();
    });
});
