// Filling the index of conversations and asking it, on 2,000 documents of 4 pieces. No text becomes a vector here,
// so the searches go by words alone, as they do in the app while no model is loaded.
import * as sqliteVec from 'sqlite-vec';
import type Database from 'better-sqlite3';
import { getProjectDb, setProjectDbInitializer } from '../../../src/main/db/database';
import { CONVERSATION_CORPUS } from '../../../src/main/retrieval/corpora';
import { escapeFtsMatchQuery } from '../../../src/main/retrieval/fts-query';
import { searchConversationMemory, type TranscriptSearchHit } from '../../../src/main/retrieval/memory-search';
import { RetrievalStore } from '../../../src/main/retrieval/retrieval-store';
import type { ChunkInput, CorpusDocumentRef, LexicalHit } from '../../../src/main/retrieval/types';
import { loadVecExtensionFrom } from '../../../src/main/retrieval/vec-support';
import { placeBoard } from '../board';
import { caseFrom, read, speedCase } from '../kit';

/** The width of the vectors of the app's usual model. */
const DIMENSIONS = 384;
const documents = JSON.parse(read('documents.json')) as Array<{ document: CorpusDocumentRef; chunks: ChunkInput[] }>;

placeBoard();
setProjectDbInitializer((database) => loadVecExtensionFrom(database, sqliteVec.getLoadablePath()));

const opened = (id: string): Database.Database => { const database = getProjectDb(id); new RetrievalStore(database).ensureVecTable(DIMENSIONS); return database; };
function fill(database: Database.Database, pieces = documents): number {
  const store = new RetrievalStore(database);
  let inserted = 0;
  for (const { document, chunks } of pieces) inserted += store.upsertDocument(document, chunks).insertedIds.length;
  return inserted;
}
const found = (hits: LexicalHit[]): string => `${hits.length} ${hits.map(({ chunkId, bm25, snippet }) => `${chunkId} ${bm25.toFixed(6)} ${snippet}`).join('|')}`;
const recalled = (hits: TranscriptSearchHit[]): string => `${hits.length} ${hits.map((hit) => `${hit.sessionId} ${hit.taskTitle} ${hit.agentName} ${hit.role} ${hit.turnTs} ${hit.matchStart}-${hit.matchEnd} ${hit.matchCount} ${hit.score.toFixed(9)} ${hit.snippet}`).join('|')}`;

export default (async (): Promise<void> => {
  let made = 0;
  await caseFrom('index 2,000 documents', () => { made += 1; return opened(`new-${made}`); }, (database) => fill(database), String);

  const board = opened('board');
  fill(board);
  const store = new RetrievalStore(board);
  const some = documents.slice(0, 100);
  await speedCase('look at 100 documents that did not change', () => fill(board, some), String);

  const ask = (words: string): LexicalHit[] => store.searchLexical(escapeFtsMatchQuery(words) ?? '', 32, CONVERSATION_CORPUS);
  await speedCase('ask a word that most pieces have', () => ask('terminal'), found);
  await speedCase('ask a word that 4 pieces have', () => ask('zanzibar'), found);
  await speedCase('ask three words', () => ask('terminal output reads'), found);
  await speedCase('ask a phrase', () => store.searchLexical('"terminal output reads"', 32, CONVERSATION_CORPUS), found);

  const projects = [{ id: 'board', name: 'Board' }];
  await speedCase('search_conversation_memory, a common word', () => searchConversationMemory({ query: 'terminal', projects }), recalled);
  await speedCase('search_conversation_memory, a rare word', () => searchConversationMemory({ query: 'zanzibar', projects }), recalled);
})();
