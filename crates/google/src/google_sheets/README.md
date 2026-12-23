# Google Sheets

The tables of one Google spreadsheet on the `table` contract. Status: mocked.

```html
<GoogleSheets account=$entity:office spreadsheet="1OrdersOfThePottery"
	verbs=["table", "table/append", "table/update"]/>
```

Enable the *Google Sheets API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md). `spreadsheet` is the part of its address between `/d/` and `/edit`.

## What a table is

- Each table a person made with *Convert to table*, its columns typed as they typed them.
- Each tab that holds none, its first row naming its columns. A column with no name there is left out, and two of one name are refused until one is renamed.

A tab that holds a table is not itself listed, nor is one that is a chart or a connected source.

## Cells

| Column | Read and written as |
|---|---|
| of a tab, or a chip of a table's | whatever the cell holds: text, a number, true or false |
| number, currency, percent, rating | a number, a whole percent being 1 |
| checkbox | true or false |
| dropdown | one of its choices, or several with `, ` between them where it takes several |
| date | `2027-03-01` |
| date and time | `2027-03-01T09:30:00`, in the spreadsheet's own zone |
| time | `09:30:00` |

A day in a tab is the number Google keeps it as, since only a typed column says that a number is one. Text is written as text, whatever it begins with, so `=1+1` from a form is four characters and never a sum.

## Scopes

Reading asks for `spreadsheets.readonly`, writing for `spreadsheets`. Google has no scope for one spreadsheet that a person only names: `drive.file` reaches those your client made or was handed, and will do where it was granted.

## What is not promised

- **A row has no id.** Its reference is its place and a digest of what was typed in it, read again before each write. One that moved or changed is refused as such, and nothing is written. A person who inserts a row in the moment between that and the write can still have it land beside where it was meant.
- A write is done once, however often its reply is lost. It leaves a small mark in the spreadsheet's developer metadata, both or neither, which is in no cell and which this keeps to a few hundred. Google warns that someone who views the spreadsheet might still come across it.
- A row is added after the last that holds something, however many empty ones stand above it. Only a table with no footer that is full to its last row has those filled instead. Adding to a table reads on until an empty row, a read for each 1,000.
- `table/find` and `table/upsert` read every row, refusing past 10,000.
- Google allows a person 60 reads and 60 writes a minute, and a read of rows here is two.
- A change is not told. Google tells one of the file alone, which is Google Drive's to watch.
