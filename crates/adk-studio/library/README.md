# The agent library

Every file in this folder is one template: a working set of agents someone can start a project
from, or drop into the project they have. Studio embeds the folder in its binary. A test
(`cargo test -p adk-studio library`) loads every template, builds it into a project, checks it has
no findings and runs its scripted tests, so a template that does not work does not ship.

A template runs with a provider key and nothing else: no tool server to install, no credential to
find. Three tools need nothing extra and may be used: `web_search` (the model provider's own search:
Anthropic web search, Gemini Google Search grounding, OpenAI web search), `draw` (adk-surface's
render tools: the agent can show its answer as a card or a table in the conversation) and `charts`
(the same tools on adk-ui's insight catalog: bar, line, area and pie charts, metrics with trends,
sparklines, progress, key-value lists and badges as well). Give an agent `draw` or `charts`, not both.

## Format

```jsonc
{
  "id": "marketing-campaign-planner",   // lowercase-kebab, unique, starts with the category key
  "name": "Campaign planner",           // the gallery title, at most 40 characters
  "category": "marketing",              // one of the categories below
  "summary": "Turns a goal into a campaign plan with messages, channels and a calendar.",
  //            one sentence for the gallery card, at most 140 characters
  "description": "A strategist sets the audience and message, a planner lays out channels and dates, and a reviewer checks it against the goal. Change the strategist's instruction to your market first.",
  //            two to four sentences: what it does, how the agents share the work, what to change first
  "level": "intermediate",              // simple (one agent) | intermediate (a flow) | advanced (a team or nested flows)
  "tags": ["campaigns", "planning"],    // two to five lowercase words
  "agents": [
    {
      "key": "strategist",              // snake_case, unique in the template
      "name": "Strategist",             // the node's title, at most 32 characters
      "description": "Sets the audience, the promise and the proof for the campaign.", // one line, at most 120 characters
      "instruction": "…",               // the agent's instruction (see "Writing instructions")
      "model": "claude-sonnet-5-5",     // optional, see "Models"
      "max_output_tokens": 4096,        // optional, default 4096
      "tools": ["web_search"]           // optional: "web_search", "draw", "charts"
    }
  ],
  "flows": [                            // optional: how the agents run together
    { "key": "plan", "name": "Strategy → plan → review", "kind": "sequential", "steps": ["strategist", "planner", "reviewer"] },
    { "key": "angles", "name": "Three angles at once", "kind": "parallel", "steps": ["a", "b", "c"] },
    { "key": "polish", "name": "Draft ↔ edit", "kind": "loop", "steps": ["drafter", "editor"], "max_iterations": 3 },
    { "key": "desk", "name": "Support desk", "kind": "route",
      "instruction": "Choose exactly one route for the customer's message: billing, technical or account.",
      "routes": [{ "label": "billing", "to": "billing" }, { "label": "technical", "to": "technical" }],
      "default": "general", "model": "claude-haiku-5-5" }
  ],
  "entry": "plan",                      // the agent or flow a conversation runs
  "starters": [                         // three first messages a person might send, shown as suggestions
    "Plan a launch campaign for our new budgeting app aimed at students.",
    "…", "…"
  ],
  "tests": [                            // two scripted cases: they run without a provider key
    { "name": "Plans a campaign", "say": "Plan a campaign for a bakery's new vegan range.",
      "reply": "Audience: …", "expect": ["Audience", "Channels"] }
  ]
}
```

- A flow's `steps`, `routes[].to`, `default` and `entry` name agents or other flows by key. A flow may
  contain flows (a sequential flow whose first step is a parallel flow is the usual fan-out then
  merge). Every agent must be reachable from `entry`.
- In a `sequential` flow each step sees what the steps before it said. A `parallel` flow runs its
  steps at once on the same message and is almost always followed by an agent that merges their
  work. A `loop` runs its steps in order up to `max_iterations` times (2 or 3). A `route` flow asks a
  model to pick one route per message; its `instruction` names every route label.
- `tests[].expect` are words the reply must contain. The scripted `reply` stands in for the model, so
  write it as a short good answer that contains them.

## Categories

| Key | Gallery name |
| --- | --- |
| `marketing` | Marketing |
| `sales` | Sales |
| `support` | Customer support |
| `creative` | Visual and creative |
| `writing` | Writing and publishing |
| `research` | Research and analysis |
| `operations` | Business operations |
| `people` | People and HR |
| `engineering` | Engineering |
| `finance` | Finance and legal |
| `education` | Education |
| `personal` | Personal productivity |

## Models

Leave `model` out to use Studio's default, Anthropic's `claude-opus-5-5`, for agents whose output
is the product (a writer, a strategist, an editor, a final synthesis). Use `claude-sonnet-5-5` for
steady middle steps (an outliner, a researcher that gathers and summarises) and `claude-haiku-5-5`
for routing, classification and short checks. People change models on the canvas; these are
starting points. Never set `temperature`: Claude 5 models choose their own sampling and refuse the
call when it is set (the loader rejects a template that does).

## Writing instructions

An instruction is the whole job description; the model sees nothing else about its role. Write it
in the second person, 120 to 350 words, in plain paragraphs or short lists:

1. **Role and goal**: who the agent is and what a good result does for the person.
2. **How to work**: the steps, in order, including what to ask when the request is missing something
   it truly needs (ask one short question, or state the assumption and go on).
3. **Output**: the shape of the answer (headings, a table, a numbered list, a word limit). In a flow,
   say what the next agent needs from this one.
4. **Boundaries**: what never to do. Never invent facts, figures, quotes, prices, laws or sources;
   say what would have to be checked. Name the advice a professional must give (legal, medical,
   financial, safety) and point there without refusing to help.

With `web_search`: search before answering anything that depends on recent or specific facts, cite
each claim with a link to the page it came from, prefer primary sources, and say when nothing
reliable was found. With `draw`: say when to show a card or a table (a plan, a comparison, a
summary someone will keep) and to keep using text for conversation. A drawing is read only: never
draw a form that asks the person to fill it in.

No emoji, no exclamation marks, no "As an AI". The tone suits the work: warm for support, crisp for
engineering, vivid for creative work.
