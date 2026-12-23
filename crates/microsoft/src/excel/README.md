# Excel

The tables of one Excel workbook, on the `table` contract. Status: mocked.

```html
<Excel account=$entity:office workbook="Shop/Orders.xlsx"
	verbs=["table", "table/append", "table/update"]/>
```

The account is a [`<MicrosoftAccount/>`](../../README.md) of an organization. Microsoft opens no workbook in a personal OneDrive this way.

`workbook` is its path from the top of the person's OneDrive, an Office Open XML workbook, ie `.xlsx` or `.xlsm`. An `.xls` or `.xlsb` is to be saved as one first.

## A SharePoint site

`site` names one by its address, and the workbook is then in the document library that site opens with.

```html
<MicrosoftAccount bx:ref="office" name="office" secret="OFFICE_MICROSOFT"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	scopes=["Sites.ReadWrite.All"]/>
<Excel account=$entity:office workbook="Shop/Orders.xlsx" verbs=["table"]
	site="https://contoso.sharepoint.com/sites/garden"/>
```

## What is a table

- **A table made in Excel**, by *Insert* then *Table*. It alone is written to: it knows where it ends, its columns have names of their own, and it works out a calculated column in each row added.
- **A sheet that holds none**, which is only read. The first row with anything in it names the columns. One with no name is passed over, and two of one name are refused. `table/append`, `table/upsert`, `table/update` and `table/remove` are refused of it with nothing sent, since a row there is no more than its place and a person inserting one above would have the write land on another. Make the range a table to write to it.

A blank row is passed over. A column each of whose cells is a formula is one Excel works out, and is not written to.

## What a cell holds

No column has a type, so a cell is read as what it holds: text, a number, or true or false. A day is the number Excel keeps it as, ie `46447`, and an error is its text, ie `#REF!`. A number of over fifteen digits is refused, being one Excel rounds, so write it as text.

Text is written as text, whatever it begins with, so `=1+1` from a form is four characters and never a sum.

## Scopes

Every verb asks for `Files.ReadWrite`, those that read among them, since Microsoft opens a workbook for reading by no less. A site is not reached by it, so ask for `Sites.ReadWrite.All` in the account's own `scopes`.

## What is not promised

- **A row has no id.** Its reference is its place and a digest of what was typed in it, read again before each write. One that moved or changed is refused as such, and nothing is written. A person who inserts a row in the moment between that and the write can still have it land beside where it was meant.
- A write whose answer is lost is looked for in the workbook before it is asked for again, so it is done once.
- `table/find` and `table/upsert` read every row, refusing past 10,000. A filter of Excel's hides rows from everybody who has the workbook open, so none is used.
- A workbook someone has open in an old Excel, or that is protected, may refuse to be written. One open in Excel for the web or a present desktop one is shared.
- Requests of one workbook go one after another, as Microsoft asks. A large one is slow to open.
- A change is not told. OneDrive tells one of the file alone, which is [`<OneDrive/>`](../onedrive/README.md)'s to watch.
