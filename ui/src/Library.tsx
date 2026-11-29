/** The agent library: ready-made, tested templates for common jobs. Used on
 *  the new-project screen (start a project from one) and inside a project
 *  (add one's agents beside what is there). */

import { useEffect, useMemo, useRef, useState } from 'react';
import type { LibraryListing, LibraryTemplate } from './api';
import { TOOL_WORDS, findTemplates, flowSentence, flowsInOrder, modelLabel, shapeLine } from './libraryModel';

interface Props {
  /** `null` while it loads. */
  listing: LibraryListing | null;
  /** Why it could not be loaded. */
  error?: string | null;
  /** The action on a chosen template. */
  actionLabel: string;
  onUse: (template: LibraryTemplate) => void;
  /** Why the action cannot run yet (for example, the project has no name). */
  blocked?: string | null;
  busy?: boolean;
  /** Put focus in the search box when shown. */
  autoFocus?: boolean;
}

export function Library({ listing, error = null, actionLabel, onUse, blocked = null, busy = false, autoFocus = false }: Props) {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<string | null>(null);
  const [chosenId, setChosenId] = useState<string | null>(null);
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (autoFocus && listing) search.current?.focus();
  }, [autoFocus, listing]);

  const shown = useMemo(
    () => (listing ? findTemplates(listing.templates, query, category) : []),
    [listing, query, category],
  );
  const chosen = shown.find((template) => template.id === chosenId) ?? null;

  if (error) return <div className="empty">The library could not be loaded: {error}</div>;
  if (!listing) return <div className="empty">Loading the agent library…</div>;

  return (
    <div className="library">
      <div className="library-bar">
        <input
          ref={search}
          type="search"
          className="library-search"
          aria-label="Search the agent library"
          placeholder={`Search ${listing.templates.length} templates: support, blog, research…`}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>
      <div className="library-cats" role="group" aria-label="Categories">
        <button type="button" className="chip" aria-pressed={category === null} onClick={() => setCategory(null)}>
          All <span className="filter-count">{listing.templates.length}</span>
        </button>
        {listing.categories.map((entry) => (
          <button key={entry.key} type="button" className="chip" aria-pressed={category === entry.key}
            onClick={() => setCategory(category === entry.key ? null : entry.key)}>
            {entry.name} <span className="filter-count">{entry.count}</span>
          </button>
        ))}
      </div>
      <div className={`library-body${chosen ? ' with-detail' : ''}`}>
        <div className="library-grid" role="list">
          {shown.map((template) => (
            <button
              key={template.id}
              type="button"
              role="listitem"
              className={`library-card${template.id === chosenId ? ' chosen' : ''}`}
              aria-pressed={template.id === chosenId}
              onClick={() => setChosenId(template.id === chosenId ? null : template.id)}
            >
              <span className="library-card-head">
                <b>{template.name}</b>
                <span className={`library-level ${template.level}`}>{template.level}</span>
              </span>
              <span className="library-card-cat">{template.category_name}</span>
              <span className="library-card-summary">{template.summary}</span>
              <span className="library-card-foot">
                <span>{shapeLine(template)}</span>
                {template.tools.map((tool) => <span key={tool} className="library-tool">{TOOL_WORDS[tool]}</span>)}
              </span>
            </button>
          ))}
          {shown.length === 0 && (
            <div className="empty">No template matches. Try fewer words, or another category.</div>
          )}
        </div>
        {chosen && (
          <TemplateDetail template={chosen} actionLabel={actionLabel} onUse={onUse} blocked={blocked} busy={busy}
            onClose={() => setChosenId(null)} />
        )}
      </div>
    </div>
  );
}

function TemplateDetail({ template, actionLabel, onUse, blocked, busy, onClose }: {
  template: LibraryTemplate;
  actionLabel: string;
  onUse: (template: LibraryTemplate) => void;
  blocked: string | null;
  busy: boolean;
  onClose: () => void;
}) {
  const flows = flowsInOrder(template);
  return (
    <aside className="library-detail" aria-label={`${template.name} template`}>
      <div className="library-detail-head">
        <div>
          <h3>{template.name}</h3>
          <span className="library-card-cat">{template.category_name} · {template.level} · {shapeLine(template)}</span>
        </div>
        <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>×</button>
      </div>
      <p>{template.description}</p>

      <h4>Agents</h4>
      <ul className="library-agents">
        {template.agents.map((agent) => (
          <li key={agent.key}>
            <span className="library-agent-name">
              <b>{agent.name}</b>
              <span className="library-model">{modelLabel(agent.model)}</span>
              {(agent.tools ?? []).map((tool) => <span key={tool} className="library-tool">{TOOL_WORDS[tool]}</span>)}
            </span>
            <span>{agent.description}</span>
          </li>
        ))}
      </ul>

      {flows.length > 0 && (
        <>
          <h4>How they work together</h4>
          <ul className="library-flows">
            {flows.map((flow) => <li key={flow.key}><b>{flow.name}</b>{' '}{flowSentence(template, flow)}</li>)}
          </ul>
        </>
      )}

      <h4>Try saying</h4>
      <ul className="library-starters">
        {template.starters.map((starter) => <li key={starter}>{starter}</li>)}
      </ul>

      <p className="hint">
        Runs with an Anthropic key and nothing else to install. It comes with {template.tests.length} test{template.tests.length === 1 ? '' : 's'} that run for free;
        every agent and instruction is yours to change.
      </p>
      <div className="library-action">
        <button type="button" className="btn primary" disabled={busy || blocked !== null} title={blocked ?? undefined}
          onClick={() => onUse(template)}>
          {actionLabel}
        </button>
        {blocked && <span className="hint">{blocked}</span>}
      </div>
    </aside>
  );
}
