import assert from "node:assert/strict";
import { test } from "node:test";
import forward, { type Env } from "./forward.ts";

test("every request reaches the one relay instance and its answer comes back unchanged", async () => {
  const names: string[] = [];
  const answers: Response[] = [];
  const env: Env = {
    RELAY: {
      getByName(name) {
        names.push(name);
        return {
          async fetch() {
            const answer = new Response("{}", { headers: { "cache-control": "no-store" } });
            answers.push(answer);
            return answer;
          },
        };
      },
    },
  };
  const requests = [
    new Request("https://relay.example/film/tmdb/1"),
    new Request("https://relay.example/show/tvdb/2"),
    new Request("https://relay.example/search/film?q=a&year=2001"),
    new Request("https://relay.example/tmdb/movie/3?append_to_response=keywords", { headers: { "user-agent": "bowerbird/1.0.0" } }),
    new Request("https://another.example/about"),
    new Request("https://relay.example/tvdb/login", { method: "POST", body: "{}" }),
  ];

  const got = await Promise.all(requests.map((request) => forward.fetch(request, env)));

  assert.deepEqual(new Set(names), new Set(["relay"]), "one instance name");
  assert.equal(names.length, requests.length, "each request asked for it");
  got.forEach((answer, i) => assert.equal(answer, answers[i], "the relay's own answer"));
});
