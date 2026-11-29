import { useEffect, useState } from 'react';
import { Icon, type IconName } from './Icon';

export interface OnboardingStep {
  id: string;
  icon: IconName;
  eyebrow: string;
  title: string;
  description: string;
  points: string[];
}

/** A friendly introduction to building in Studio. The reader controls progress;
 *  there are deliberately no timers or simulated completion. */
export const ONBOARDING_STEPS: OnboardingStep[] = [
  {
    id: 'welcome', icon: 'spark', eyebrow: 'Welcome',
    title: 'Welcome to ADK Studio!',
    description: 'ADK Studio is a visual builder for creating AI agents and workflows. Let\'s walk through the basics and get you ready to build.',
    points: [
      'Build agents and workflows visually.',
      'Test and debug your project before it goes live.',
      'Build, export, and deploy production-ready projects.',
    ],
  },
  {
    id: 'create-project', icon: 'folder', eyebrow: '1 · Create',
    title: 'Create a Project',
    description: 'Start by creating a project. It keeps your agents, workflow, tools, tests, and settings together.',
    points: [
      'Choose New project to start from scratch.',
      'Give your project a clear, descriptive name.',
      'Or start with a template or describe what you want to build.',
    ],
  },
  {
    id: 'add-agents', icon: 'agent', eyebrow: '2 · Add agents',
    title: 'Add Agents',
    description: 'Drag agents from the palette onto the canvas. Start with an LLM agent, then add structure when your job needs more than one agent.',
    points: [
      'LLM Agent: handles a task using a model, instructions, and tools.',
      'Sequential, Parallel, and Loop: control how work is carried out.',
      'Team: lets agents delegate and hand work to one another.',
    ],
  },
  {
    id: 'action-nodes', icon: 'bolt', eyebrow: '3 · Add actions',
    title: 'Add Action Nodes',
    description: 'Action nodes handle reliable, non-AI work in your workflow, such as calling an API, changing data, making a decision, or sending a notification.',
    points: [
      'Use Trigger to start a workflow from a webhook, schedule, or event.',
      'Use HTTP, Database, Transform, or Code to work with data.',
      'Use Switch to choose a path and Email or Notification to send an update.',
    ],
  },
  {
    id: 'connect-nodes', icon: 'link', eyebrow: '4 · Connect',
    title: 'Connect Your Flow',
    description: 'Connect agents and actions by dragging from one node\'s output handle to another node\'s input handle.',
    points: [
      'Connections show how work and data move through your project.',
      'Select a connection when you need to inspect or remove it.',
      'Use auto layout to tidy a busy canvas.',
    ],
  },
  {
    id: 'configure-agents', icon: 'settings', eyebrow: '5 · Configure',
    title: 'Configure Each Step',
    description: 'Select an agent or action to open its settings in the inspector. This is where you tell each step what to do.',
    points: [
      'Give every agent clear instructions and choose its model.',
      'Add the tools, memory, and guardrails the agent needs.',
      'Fill in each action\'s inputs, conditions, and outputs.',
    ],
  },
  {
    id: 'build-test', icon: 'run', eyebrow: '6 · Test',
    title: 'Build & Test',
    description: 'Check your project, run test cases, and then try a live conversation. Studio shows you what happened so problems are easier to fix.',
    points: [
      'Open Findings to see exactly what needs attention.',
      'Use Tests for repeatable checks without spending model tokens.',
      'Use Console and Timeline to inspect a live run step by step.',
    ],
  },
  {
    id: 'complete', icon: 'flag', eyebrow: 'Ready',
    title: 'You\'re Ready!',
    description: 'You now know the basics of ADK Studio. Start with a small project, test it, and add more agents or actions as you need them.',
    points: [
      'Browse templates when you want a head start.',
      'Use Build to generate output and Publish when you are ready to release.',
      'Open Help → Start tutorial whenever you want to see this guide again.',
    ],
  },
];

export function Onboarding({ onDismiss }: { onDismiss: () => void }) {
  const [index, setIndex] = useState(0);
  const step = ONBOARDING_STEPS[index]!;
  const first = index === 0;
  const last = index === ONBOARDING_STEPS.length - 1;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onDismiss();
      else if (event.key === 'ArrowLeft') setIndex((current) => Math.max(0, current - 1));
      else if (event.key === 'ArrowRight') {
        if (last) onDismiss();
        else setIndex((current) => Math.min(ONBOARDING_STEPS.length - 1, current + 1));
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [last, onDismiss]);

  return (
    <div className="onboarding-backdrop" role="dialog" aria-modal="true" aria-labelledby="onboarding-title">
      <section className="onboarding-card">
        <div className="onboarding-progress" aria-label={`Step ${index + 1} of ${ONBOARDING_STEPS.length}`}>
          {ONBOARDING_STEPS.map((candidate, stepIndex) => (
            <button key={candidate.id} type="button"
              className={stepIndex <= index ? 'complete' : ''}
              aria-label={`Go to ${candidate.title}`}
              aria-current={stepIndex === index ? 'step' : undefined}
              onClick={() => setIndex(stepIndex)} />
          ))}
        </div>

        <header className="onboarding-head">
          <span>{step.eyebrow}</span>
          <button type="button" aria-label="Close tutorial" title="Close tutorial" onClick={onDismiss}>×</button>
        </header>

        <div className="onboarding-body">
          <div className="onboarding-icon"><Icon name={step.icon} size={24} /></div>
          <div>
            <h2 id="onboarding-title">{step.title}</h2>
            <p>{step.description}</p>
          </div>
          <ul>{step.points.map((point) => <li key={point}><span>✓</span>{point}</li>)}</ul>
        </div>

        <footer className="onboarding-actions">
          <button type="button" className="link" onClick={onDismiss}>Skip for now</button>
          <div>
            {!first && <button type="button" onClick={() => setIndex((current) => current - 1)}>Back</button>}
            <button type="button" className="primary" autoFocus
              onClick={() => last ? onDismiss() : setIndex((current) => current + 1)}>
              {last ? 'Get started' : 'Next'}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}
