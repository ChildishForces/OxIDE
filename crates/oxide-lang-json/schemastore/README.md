# SchemaStore's catalog

`catalog.json` is [SchemaStore](https://www.schemastore.org)'s catalog
(`https://www.schemastore.org/api/json/catalog.json`, Apache-2.0: `LICENSE`),
modified: each schema reduced to its name, URL and the `fileMatch` patterns
for JSON files, written compactly as `[name, url, [patterns]]` (D-906).

It is the copy OxIDE starts with; the JSON language refreshes it from
SchemaStore into the cache folder once a week. To update this copy, fetch
the catalog again and run the filter in D-906.
