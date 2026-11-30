import assert from "node:assert/strict";
import test from "node:test";
import { ApiError, isMissingRoute } from "../src/apiError.ts";

test("an older server without the route has no clips", () => {
  assert.equal(isMissingRoute(new ApiError("Request failed: 404", 404)), true);
});

test("a book not listed yet during a library scan does not mean the server lacks clips", () => {
  assert.equal(isMissingRoute(new ApiError("Book not found", 404)), false);
  assert.equal(isMissingRoute(new ApiError("Service unavailable", 503)), false);
  assert.equal(isMissingRoute(new Error("offline")), false);
});
