import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import { reactive } from 'vue';
import { useRatingGoal } from './useRatingGoal';

const KEY = 'image-sorter-goal-7';

let wrapper;
let state;
let broadcastGoal;

function mountGoal(voteCount = 0) {
    wrapper?.unmount();
    state = reactive({ voteCount });
    broadcastGoal = vi.fn();
    let api;
    wrapper = mount({
        setup() {
            api = useRatingGoal({ folder: { id: 7 }, state, isDisplayWindow: false, broadcastGoal });

            return () => null;
        },
    });

    return api;
}

function serverSays(api, voteCount) {
    state.voteCount = voteCount;
    api.updateGoal();
}

function otherTabSaves(goal) {
    localStorage.setItem(KEY, JSON.stringify(goal));
    window.dispatchEvent(new StorageEvent('storage', { key: KEY }));
}

beforeEach(() => {
    vi.useFakeTimers();
});

afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
    vi.restoreAllMocks();
    vi.useRealTimers();
    localStorage.clear();
});

describe('useRatingGoal', () => {
    it('counts from the votes already cast, and restores after a refresh', () => {
        const api = mountGoal(20);
        api.startGoal(10);
        serverSays(api, 24);
        expect(api.goal.value).toEqual({ target: 10, done: 4, reached: false });

        expect(mountGoal(24).goal.value).toEqual({ target: 10, done: 4, reached: false });
    });

    it('never goes into debt when votes older than the goal are cancelled', () => {
        const api = mountGoal(20);
        api.startGoal(10);
        serverSays(api, 18);
        expect(api.goal.value.done).toBe(0);

        serverSays(api, 19);
        expect(api.goal.value.done).toBe(1);
    });

    it('celebrates once for a few seconds, and not again after a cancel, re-vote, or refresh', () => {
        let api = mountGoal(0);
        api.startGoal(2);
        serverSays(api, 2);
        expect(api.celebratedTarget.value).toBe(2);
        expect(broadcastGoal).toHaveBeenLastCalledWith(true);

        vi.advanceTimersByTime(5000);
        expect(api.celebratedTarget.value).toBeNull();

        serverSays(api, 1);
        serverSays(api, 2);
        expect(api.celebratedTarget.value).toBeNull();
        expect(broadcastGoal).toHaveBeenLastCalledWith(false);

        api = mountGoal(2);
        expect(api.celebratedTarget.value).toBeNull();
        expect(api.goal.value.reached).toBe(true);
    });

    it('celebrates each new goal, counted from where the last one ended', () => {
        const api = mountGoal(0);
        api.startGoal(1);
        serverSays(api, 3);
        vi.advanceTimersByTime(5000);

        api.startGoal(1);
        expect(api.goal.value).toEqual({ target: 1, done: 0, reached: false });
        serverSays(api, 4);
        expect(api.celebratedTarget.value).toBe(1);
    });

    it('keeps the progress when the target is changed, and forgets the goal when cleared', () => {
        const api = mountGoal(0);
        api.startGoal(10);
        serverSays(api, 4);
        api.changeTarget(20);
        expect(api.goal.value).toEqual({ target: 20, done: 4, reached: false });

        api.clearGoal();
        expect(api.goal.value).toBeNull();
        expect(mountGoal(4).goal.value).toBeNull();
    });

    it('follows goal changes from another tab without celebrating them again', () => {
        const api = mountGoal(5);
        otherTabSaves({ target: 3, baseline: 5, reached: false });
        expect(api.goal.value.target).toBe(3);

        otherTabSaves({ target: 3, baseline: 5, reached: true });
        serverSays(api, 8);
        expect(api.celebratedTarget.value).toBeNull();
    });

    it('does not move the starting point because this page is out of date', () => {
        localStorage.setItem(KEY, JSON.stringify({ target: 10, baseline: 50, reached: false }));
        const api = mountGoal(40);
        serverSays(api, 51);

        expect(api.goal.value.done).toBe(1);
    });

    it('still works for this page when storage is unavailable', () => {
        for (const method of ['getItem', 'setItem', 'removeItem']) {
            vi.spyOn(Storage.prototype, method).mockImplementation(() => {
                throw new Error('denied');
            });
        }
        const api = mountGoal(0);
        api.startGoal(1);
        serverSays(api, 1);
        expect(api.celebratedTarget.value).toBe(1);
    });

    it.each(['not json', '"text"', '{"target":0,"baseline":0}'])('ignores an unreadable saved goal: %s', (stored) => {
        localStorage.setItem(KEY, stored);

        expect(mountGoal(0).goal.value).toBeNull();
    });
});
