import { app, note, orGone, textOf } from '../../../record/app';

export class DiffService {
  constructor(private readonly folder: string) {}
  async getDiffFiles(input: unknown): Promise<unknown> {
    note({ filesIn: this.folder, input });
    return orGone(app.world.diffs?.[this.folder] ?? { files: [], totalInsertions: 0, totalDeletions: 0 });
  }
  async getFileContent(input: { filePath: string }): Promise<unknown> {
    note({ contentIn: this.folder, input });
    const content = orGone(app.world.contents?.[input.filePath] ?? 'gone');
    return { ...content, original: textOf(content.original), modified: textOf(content.modified) };
  }
}
