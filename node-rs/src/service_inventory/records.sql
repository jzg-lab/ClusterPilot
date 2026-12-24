CREATE TABLE IF NOT EXISTS service_check(
   slot INTEGER PRIMARY KEY, anchor TEXT NOT NULL,
   observed INTEGER NOT NULL, request TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS service_item(
   device INTEGER NOT NULL, item INTEGER NOT NULL, position INTEGER NOT NULL,
   added INTEGER NOT NULL, answered INTEGER NOT NULL, body TEXT NOT NULL CHECK(json_valid(body)),
   PRIMARY KEY(device,item)
) STRICT;
CREATE TABLE IF NOT EXISTS service_delta(
   task TEXT NOT NULL, device INTEGER NOT NULL, item INTEGER NOT NULL,
   change TEXT NOT NULL, body TEXT NOT NULL CHECK(json_valid(body)),
   PRIMARY KEY(task,device,item)
) STRICT;
