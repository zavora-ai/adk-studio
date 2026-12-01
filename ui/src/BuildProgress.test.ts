import { describe, expect, it } from 'vitest';
import { currentStep } from './BuildProgress';

// Steps: 0 snapshot, 1 queued, 2 compiling and checking, 3 verified, 4 starting.
describe('currentStep', () => {
  it('starts on the snapshot', () => {
    expect(currentStep(null, false, false)).toBe(0);
  });

  it('shows compiling while a local build is asked for and has not answered', () => {
    expect(currentStep(null, true, false)).toBe(2);
  });

  it('follows the build record once there is one', () => {
    expect(currentStep('queued', true, false)).toBe(1);
    expect(currentStep('building', true, false)).toBe(2);
  });

  it('moves to starting the agents as soon as the build is verified', () => {
    expect(currentStep('succeeded', true, false)).toBe(4);
    expect(currentStep('succeeded', true, true)).toBe(4);
  });

  it('has no step under way for a failed build', () => {
    expect(currentStep('failed', true, false)).toBe(-1);
  });
});
