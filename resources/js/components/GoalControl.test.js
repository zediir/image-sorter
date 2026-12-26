import { afterEach, describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import GoalControl from './GoalControl.vue';

let wrapper;

function mountControl(props = {}) {
    wrapper = mount(GoalControl, { props, attachTo: document.body });

    return wrapper;
}

function button(text) {
    return wrapper.findAll('button').find((candidate) => candidate.text() === text);
}

afterEach(() => {
    wrapper?.unmount();
});

describe('GoalControl', () => {
    it('offers 100 by default and gives up focus once submitted, so the hotkeys work again', async () => {
        mountControl();
        await button('Set a goal').trigger('click');
        const input = wrapper.get('input');
        expect(input.element.value).toBe('100');
        expect(document.activeElement).toBe(input.element);

        await wrapper.get('form').trigger('submit');

        expect(wrapper.emitted('start')).toEqual([[100]]);
        expect(document.activeElement).toBe(document.body);
    });

    it.each(['', '0', '-5', '2.5'])('refuses "%s" as a goal', async (value) => {
        mountControl();
        await button('Set a goal').trigger('click');
        await wrapper.get('input').setValue(value);
        await wrapper.get('form').trigger('submit');

        expect(wrapper.emitted('start')).toBeUndefined();
    });

    it('can change or clear a goal in progress', async () => {
        mountControl({ goal: { target: 100, done: 42, reached: false } });
        expect(wrapper.text()).toContain('42 / 100');

        await button('Change').trigger('click');
        await wrapper.get('input').setValue(150);
        await wrapper.get('form').trigger('submit');
        await button('Clear').trigger('click');

        expect(wrapper.emitted('change')).toEqual([[150]]);
        expect(wrapper.emitted('clear')).toHaveLength(1);
    });

    it('offers another round or a new goal once reached', async () => {
        mountControl({ goal: { target: 100, done: 103, reached: true } });
        expect(wrapper.text()).toContain('103 / 100');
        await button('Another 100').trigger('click');
        await button('New goal').trigger('click');
        await wrapper.get('input').setValue(30);
        await wrapper.get('form').trigger('submit');

        expect(wrapper.emitted('start')).toEqual([[100], [30]]);
    });

    it('explains how to continue when sorting ends before the goal', async () => {
        const goal = { target: 100, done: 63, reached: false };
        mountControl({ goal, sortingDone: true, canRefine: true });
        expect(wrapper.text()).toContain('63 of 100. Keep refining ratings');

        await wrapper.setProps({ canRefine: false });
        expect(wrapper.text()).toContain('no pairs left to refine');
    });
});
