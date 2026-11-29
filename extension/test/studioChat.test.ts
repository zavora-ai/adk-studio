import { describe, expect, it } from 'vitest';
import { answerInChat, chatAnswer, fenced, type ChatBuilder } from '../src/core/studioChat';
import { emptyProgress } from '../src/core/builderProgress';

/** A Builder that answers from a script of events. */
function scripted(events: object[], opts: { after?: number; fail?: string } = {}) {
  const calls: string[] = [];
  const builder: ChatBuilder = {
    async continueBuilder(projectId, message) {
      calls.push(`continue ${projectId}: ${message}`);
      if (opts.fail !== undefined) throw new Error(opts.fail);
      return { id: 's1', after: opts.after ?? 0 };
    },
    async followBuilder(id, _signal, onEvent, after) {
      calls.push(`follow ${id} after ${after}`);
      for (const event of events) {
        if (onEvent(JSON.stringify(event))) return;
      }
    },
    async stopBuilder(id) {
      calls.push(`stop ${id}`);
    },
  };
  return { builder, calls };
}

function recorder() {
  const steps: string[] = [];
  const said: string[] = [];
  return { out: { progress: (step: string) => steps.push(step), markdown: (text: string) => said.push(text) }, steps, said };
}

const desk = { id: 'p1', name: 'Front desk' };

describe('@studio in the editor chat', () => {
  it('continues the latest conversation from where it was and answers with what the Builder said', async () => {
    const { builder, calls } = scripted([
      { type: 'tool', name: 'studio_edit_project', summary: 'Editing Assistant' },
      { type: 'tool_result', name: 'studio_edit_project', ok: true, summary: 'Saved revision 3 · no findings' },
      { type: 'text', text: 'Assistant now has a one-line description.' },
      { type: 'status', state: 'idle', message: null },
      { type: 'text', text: 'never read' },
    ], { after: 41 });
    const { out, steps, said } = recorder();
    const progress = await answerInChat(builder, desk, 'Describe the assistant', out, new AbortController().signal);
    expect(calls).toEqual(['continue p1: Describe the assistant', 'follow s1 after 41']);
    expect(steps).toEqual(['Asking the Builder about Front desk…', 'Editing Assistant', 'Saved revision 3 · no findings']);
    expect(progress.end).toBe('idle');
    expect(said).toEqual([
      'Assistant now has a one-line description.\n\n*Saved revision 3 of Front desk. The canvas shows the change for review.*',
    ]);
  });

  it('says why the Builder failed, after anything it said first', async () => {
    const { builder } = scripted([
      { type: 'text', text: 'Reading the project.' },
      { type: 'status', state: 'failed', message: 'no model credential' },
    ]);
    const { out, said } = recorder();
    await answerInChat(builder, desk, 'x', out, new AbortController().signal);
    expect(said[0]).toBe('Reading the project.\n\nThe builder stopped with an error: no model credential');
  });

  it('reports a server that refused the message', async () => {
    const { builder } = scripted([], { fail: 'project not found' });
    const { out, said } = recorder();
    const progress = await answerInChat(builder, desk, 'x', out, new AbortController().signal);
    expect(progress.end).toBe('failed');
    expect(said[0]).toBe('The builder stopped with an error: project not found');
  });

  it('treats a stream that closes early as a failure, not silence', async () => {
    const { builder } = scripted([{ type: 'text', text: 'Half' }]);
    const { out, said } = recorder();
    await answerInChat(builder, desk, 'x', out, new AbortController().signal);
    expect(said[0]).toContain('the connection to Studio closed before the Builder finished');
  });

  it('stops the Builder when the chat request is cancelled and answers nothing', async () => {
    const abort = new AbortController();
    const calls: string[] = [];
    const builder: ChatBuilder = {
      continueBuilder: async () => ({ id: 's9', after: 0 }),
      followBuilder: (_id, signal) => new Promise((resolve) => signal.addEventListener('abort', () => resolve())),
      stopBuilder: async (id) => {
        calls.push(`stop ${id}`);
      },
    };
    const { out, said } = recorder();
    const pending = answerInChat(builder, desk, 'x', out, abort.signal);
    await Promise.resolve();
    await Promise.resolve();
    abort.abort();
    await pending;
    expect(calls).toEqual(['stop s9']);
    expect(said).toEqual([]);
  });

  it('shows code handed to a coding agent as a block to copy', () => {
    const progress = {
      ...emptyProgress,
      end: 'idle' as const,
      text: 'The refund tool needs code.',
      handoffs: [{ task: 'Write a Rust tool `issue_refund` that calls ```the API```.', files: ['src/tools/refund.rs'] }],
    };
    const answer = chatAnswer(progress, 'Front desk');
    expect(answer).toContain('The refund tool needs code.');
    expect(answer).toContain('It touches `src/tools/refund.rs`.');
    expect(answer).toContain('````text\nWrite a Rust tool `issue_refund` that calls ```the API```.\n````');
  });

  it('fences with more backticks than the text has', () => {
    expect(fenced('plain')).toBe('```text\nplain\n```');
    expect(fenced('a ```` b')).toBe('`````text\na ```` b\n`````');
  });
});
