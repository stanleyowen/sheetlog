import { createRoot } from 'react-dom/client';
import { ready } from './excel';
import { p } from '../strings';
import { Notice, Outside, Panel } from './Panel';
import '../styles.css';
import './panel.css';

void ready().then((where) => createRoot(document.getElementById('root')!).render(
  where === 'excel' ? <Panel /> : where === 'browser' ? <Outside /> : <Notice text={p.noExcel} />,
));
