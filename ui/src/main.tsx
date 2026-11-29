import { createRoot } from 'react-dom/client';
import './theme.css';
import './app.css';
import './furniture.css';
import { App } from './App';
import { forwardHostKeys } from './embedKeys';
import { Room } from './Room';
import { readRoomQuery } from './roomModel';

forwardHostKeys();

// The agent sidebar is its own page on the same bundle: `?view=room`.
const room = readRoomQuery(window.location.search).room;
createRoot(document.getElementById('root')!).render(room ? <Room /> : <App />);
