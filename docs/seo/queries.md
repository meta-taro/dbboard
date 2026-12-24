# Search queries the download page should answer

What someone types who has never heard of dbboard. The page, the README and
`site/llms.txt` are written so that these find it; when the numbers from
Search Console say a query brings nobody, this is the list to change first.

## English

1. free desktop database client for windows and mac
2. open source database gui for postgres and mysql
3. dbeaver alternative lightweight
4. tableplus free alternative
5. desktop client for neon postgres
6. supabase database desktop client
7. turso libsql gui client
8. cloudflare d1 desktop gui
9. aurora dsql client gui
10. firestore desktop viewer read only
11. mongodb gui read only
12. redis valkey memorydb gui viewer
13. mcp server for databases read only
14. let claude code read my database safely
15. dolt commit history gui
16. mariadb system versioned table history viewer

## 日本語

1. データベース クライアント 無料 Windows Mac
2. PostgreSQL MySQL GUI ツール オープンソース
3. DBeaver 代わり 軽い
4. Neon Supabase つなぐ デスクトップ
5. Cloudflare D1 GUI
6. Firestore 中身 見る ツール
7. MCP サーバ データベース 読み取り専用
8. Claude Code データベース 安全に 読ませる
9. Redis MemoryDB GUI
10. MariaDB システムバージョニング 履歴 見る

## The two things to say that others do not

1. **An AI agent reads the same databases, safely.** dbboard ships a
   read-only MCP server beside the app: writes only on a connection a person
   opted in, and grants, `TRUNCATE` and `DROP` refused everywhere. Most
   desktop clients have no agent access of their own.
2. **History, for the databases that keep it.** The Commits tab reads Dolt
   commits, MariaDB system-versioned tables and XTDB through one view: a log
   of changes, a diff between two of them, one row's past values and when
   each row last changed. General-purpose clients show only the present.
