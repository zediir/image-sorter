import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import ImageCompareCard from './ImageCompareCard.vue';

function mountCard(props = {}) {
    return mount(ImageCompareCard, {
        props: {
            imageUrl: '/storage/images/a.jpg',
            filename: 'images/a.jpg',
            ...props,
        },
    });
}

describe('ImageCompareCard', () => {
    it('renders the image with the given url and filename as alt text', () => {
        const wrapper = mountCard();
        const img = wrapper.get('img');

        expect(img.attributes('src')).toBe('/storage/images/a.jpg');
        expect(img.attributes('alt')).toBe('images/a.jpg');
    });

    it('emits "preview" when the image is clicked', async () => {
        const wrapper = mountCard();

        await wrapper.get('img').trigger('click');

        expect(wrapper.emitted('preview')).toHaveLength(1);
    });

    it('emits "select" when the button is clicked', async () => {
        const wrapper = mountCard();
        await wrapper.get('img').trigger('load');

        await wrapper.get('button[type="button"]:last-of-type').trigger('click');

        expect(wrapper.emitted('select')).toHaveLength(1);
    });

    it('disables the select button when disabled is true', () => {
        const wrapper = mountCard({ disabled: true });

        const selectButton = wrapper.findAll('button').at(1);

        expect(selectButton.attributes('disabled')).toBeDefined();
    });

    it('disables the select button and shows a loading indicator until the image has loaded', async () => {
        const wrapper = mountCard();

        expect(wrapper.findAll('button').at(1).attributes('disabled')).toBeDefined();
        expect(wrapper.find('[data-testid="image-loading"]').exists()).toBe(true);

        await wrapper.get('img').trigger('load');

        expect(wrapper.findAll('button').at(1).attributes('disabled')).toBeUndefined();
        expect(wrapper.find('[data-testid="image-loading"]').exists()).toBe(false);
    });

    it('emits "loaded" with the image url once the image finishes loading', async () => {
        const wrapper = mountCard();

        await wrapper.get('img').trigger('load');

        expect(wrapper.emitted('loaded')).toEqual([['/storage/images/a.jpg']]);
    });

    it('resets to not-loaded and re-disables the select button when the image url changes', async () => {
        const wrapper = mountCard();
        await wrapper.get('img').trigger('load');
        expect(wrapper.findAll('button').at(1).attributes('disabled')).toBeUndefined();

        await wrapper.setProps({ imageUrl: '/storage/images/b.jpg' });

        expect(wrapper.findAll('button').at(1).attributes('disabled')).toBeDefined();
        expect(wrapper.find('[data-testid="image-loading"]').exists()).toBe(true);
    });

    it('treats a failed image load as resolved too, so the button is not permanently stuck disabled', async () => {
        const wrapper = mountCard();

        await wrapper.get('img').trigger('error');

        expect(wrapper.findAll('button').at(1).attributes('disabled')).toBeUndefined();
    });

    it('shows the hotkey hint on the select button when given one', () => {
        const wrapper = mountCard({ hotkey: '1' });

        expect(wrapper.findAll('button').at(1).text()).toContain('(1)');
    });

    it('omits the hotkey hint when none is given', () => {
        const wrapper = mountCard();

        expect(wrapper.findAll('button').at(1).text()).not.toContain('(');
    });
});
