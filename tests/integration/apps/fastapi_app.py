"""FastAPI app for integration smoke tests."""

from fastapi import FastAPI
from pydantic import BaseModel

app = FastAPI(title="Rusticorn FastAPI Smoke Test")


class Item(BaseModel):
    name: str
    price: float


@app.get("/")
async def root() -> dict[str, str]:
    return {"message": "hello from fastapi"}


@app.get("/health")
async def health() -> dict[str, str]:
    return {"status": "ok"}


@app.get("/items/{item_id}")
async def read_item(item_id: int, q: str | None = None) -> dict[str, int | str | None]:
    return {"item_id": item_id, "q": q}


@app.post("/items")
async def create_item(item: Item) -> Item:
    return item
