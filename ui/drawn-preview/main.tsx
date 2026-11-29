/** A page for looking at DrawnCard with envelopes a live agent drew (a
 *  refund form, then the confirmation card it drew after the refund ran).
 *  Dev only: served by `npx vite` at /drawn-preview/, not part of the build. */
import { createRoot } from 'react-dom/client';
import '../src/theme.css';
import { DrawnCard } from '../src/drawn/DrawnCard';
import { envelopeIn, type DrawnEnvelope } from '../src/drawn/drawnModel';
import form from './live-form.json';
import card from './live-card.json';

const formEnvelope = envelopeIn({ drawn: form }) as DrawnEnvelope;
const cardEnvelope = envelopeIn({ drawn: card }) as DrawnEnvelope;
const send = () => new Promise<void>((resolve) => setTimeout(resolve, 300));

createRoot(document.getElementById('root')!).render(
  <main style={{ display: 'flex', flexDirection: 'column', gap: 14, maxWidth: 560, margin: '0 auto', padding: '20px 16px' }}>
    <DrawnCard envelope={formEnvelope} onSend={send} agent="Assistant" />
    <DrawnCard envelope={cardEnvelope} agent="Assistant" />
    <DrawnCard envelope={formEnvelope} superseded onSend={send} />
  </main>,
);
