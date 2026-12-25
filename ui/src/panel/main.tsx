import { createRoot } from 'react-dom/client';
import { ready } from './office';
import { p } from '../strings';
import { Notice, Outside, Panel } from './Panel';
import '../styles.css';
import './panel.css';

void ready().then((where) => createRoot(document.getElementById('root')!).render(
  where === 'office' ? <Panel /> : where === 'browser' ? <Outside /> : <Notice text={p.noOffice} />,
));
