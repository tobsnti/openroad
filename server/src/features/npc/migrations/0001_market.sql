-- How many pieces of a good a trader has in stock, by the ID of the row of
-- _ItemQuotation. A good without a row here is at what that one says.

CREATE TABLE trade_stocks (
    quotation INTEGER PRIMARY KEY,
    pieces    INTEGER NOT NULL
);
