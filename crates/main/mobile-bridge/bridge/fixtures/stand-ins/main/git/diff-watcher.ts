import { note } from '../../../record/app';

export class DiffWatcher {
  subscribe(folder: string): () => void {
    note({ watches: folder });
    return () => note({ watchesNoMore: folder });
  }

  releaseUnder(pathPrefix: string): void {
    note({ releasesUnder: pathPrefix });
  }

  closeAll(): void {
    note({ watches: 'nothing more' });
  }
}
