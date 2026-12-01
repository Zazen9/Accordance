import { getTableConfig, SQLiteTable } from '/home/bruce/Projects/accordance/apps/server/node_modules/drizzle-orm/sqlite-core/index.js';
import * as schema from '/home/bruce/Projects/accordance/apps/server/src/db/schema';

const out: Record<string, { key: string; column: string; type: string }[]> = {};

for (const value of Object.values(schema)) {
  if (!(value instanceof SQLiteTable)) continue;
  const config = getTableConfig(value);
  const keyByName = new Map<string, string>();
  for (const [key, column] of Object.entries(value as unknown as Record<string, { name?: string }>)) {
    if (column && typeof column === 'object' && 'name' in column && 'columnType' in column) keyByName.set(column.name as string, key);
  }
  out[config.name] = config.columns.map((column) => {
    const mode = (column as unknown as { mode?: string }).mode;
    let type = column.dataType as string;
    if (column.columnType === 'SQLiteBoolean') type = 'boolean';
    else if (column.columnType === 'SQLiteTextJson' || column.columnType === 'SQLiteBlobJson') type = 'json';
    else if (column.columnType === 'SQLiteTimestamp' || mode === 'timestamp') type = 'timestamp';
    return { key: keyByName.get(column.name) ?? column.name, column: column.name, type };
  });
}

console.log(JSON.stringify(out, null, 2));
