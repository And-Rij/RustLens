import { useState, type FormEvent } from "react";
import { Keyboard, ListChecks, TextCursorInput, type LucideIcon } from "lucide-react";
import { errorMessage, newGameRound } from "@/api/capture-api";
import type { GameMode, GameQuestion } from "@/bindings";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import {
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemGroup,
  ItemMedia,
  ItemTitle,
} from "@/components/ui/item";

type ModeInfo = {
  title: string;
  description: string;
  task: string;
  empty: string;
  icon: LucideIcon;
};

const modes: Record<GameMode, ModeInfo> = {
  choice: {
    title: "Вибір перекладу",
    description: "Слово чи фраза з історії й чотири переклади на вибір.",
    task: "Виберіть правильний переклад.",
    empty: "Потрібно щонайменше чотири різні переклади в історії. Перекладіть ще кілька реплік.",
    icon: ListChecks,
  },
  cloze: {
    title: "Вставити слово",
    description: "Речення з пропуском і чотири слова на вибір.",
    task: "Виберіть слово для пропуску. Нижче — переклад речення або слова.",
    empty:
      "Потрібні фрази щонайменше з трьох слів і ще кілька слів тією ж мовою для варіантів. Перекладіть ще кілька реплік.",
    icon: TextCursorInput,
  },
  spelling: {
    title: "Написати слово",
    description: "Переклад поясненого слова — напишіть його мовою оригіналу.",
    task: "Напишіть слово мовою оригіналу. Нижче — рядок, де воно трапилось.",
    empty: "Тут граються пояснені слова. Виділіть слово у вікні перекладу й натисніть «Пояснити».",
    icon: Keyboard,
  },
};

type Answer = { picked: string; correct: boolean };

type GameState =
  | { status: "menu"; loading: GameMode | null; error: string | null }
  | { status: "empty"; mode: GameMode }
  | {
      status: "playing";
      mode: GameMode;
      queue: GameQuestion[];
      total: number;
      missed: GameQuestion[];
      firstTry: number;
      answer: Answer | null;
      turn: number;
    }
  | { status: "done"; mode: GameMode; total: number; firstTry: number };

const menu: GameState = { status: "menu", loading: null, error: null };

function sameAnswer(a: string, b: string) {
  return a.trim().toLocaleLowerCase() === b.trim().toLocaleLowerCase();
}

export default function GamesView() {
  const [state, setState] = useState<GameState>(menu);

  async function start(mode: GameMode) {
    // «Ще раунд» keeps the summary on screen until the next round arrives.
    setState((current) =>
      current.status === "menu" ? { status: "menu", loading: mode, error: null } : current,
    );
    try {
      const queue = await newGameRound(mode);
      setState(
        queue.length === 0
          ? { status: "empty", mode }
          : {
              status: "playing",
              mode,
              queue,
              total: queue.length,
              missed: [],
              firstTry: 0,
              answer: null,
              turn: 0,
            },
      );
    } catch (reason: unknown) {
      setState({ status: "menu", loading: null, error: errorMessage(reason) });
    }
  }

  function answer(picked: string) {
    setState((current) =>
      current.status === "playing" && !current.answer
        ? {
            ...current,
            answer: { picked, correct: sameAnswer(picked, current.queue[0].answer) },
          }
        : current,
    );
  }

  // A missed question goes to the end of the round and comes back until it is answered.
  function next() {
    setState((current) => {
      if (current.status !== "playing" || !current.answer) return current;
      const [question, ...rest] = current.queue;
      const { correct } = current.answer;
      const firstTry = current.firstTry + (correct && !current.missed.includes(question) ? 1 : 0);
      const queue = correct ? rest : [...rest, question];
      if (queue.length === 0) {
        return { status: "done", mode: current.mode, total: current.total, firstTry };
      }
      return {
        ...current,
        queue,
        firstTry,
        missed:
          correct || current.missed.includes(question)
            ? current.missed
            : [...current.missed, question],
        answer: null,
        turn: current.turn + 1,
      };
    });
  }

  if (state.status === "empty") {
    return (
      <Empty className="border">
        <EmptyHeader>
          <EmptyTitle>Замало записів для гри «{modes[state.mode].title}»</EmptyTitle>
          <EmptyDescription>{modes[state.mode].empty}</EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <Button type="button" variant="outline" onClick={() => setState(menu)}>
            До ігор
          </Button>
        </EmptyContent>
      </Empty>
    );
  }

  if (state.status === "done") {
    return (
      <Card>
        <CardHeader>
          <CardTitle>Раунд завершено</CardTitle>
          <CardDescription>
            З першої спроби: {state.firstTry} з {state.total}.
            {state.firstTry < state.total
              ? " Помилки ви вже повторили наприкінці раунду."
              : " Без жодної помилки."}
          </CardDescription>
        </CardHeader>
        <CardFooter className="gap-2">
          <Button type="button" autoFocus onClick={() => void start(state.mode)}>
            Ще раунд
          </Button>
          <Button type="button" variant="outline" onClick={() => setState(menu)}>
            До ігор
          </Button>
        </CardFooter>
      </Card>
    );
  }

  if (state.status === "playing") {
    const question = state.queue[0];
    const info = modes[state.mode];
    return (
      <Card>
        <CardHeader>
          <CardTitle>{info.title}</CardTitle>
          <CardDescription>{info.task}</CardDescription>
          <CardAction>
            <Badge variant="secondary">
              {state.total - state.queue.length} з {state.total}
            </Badge>
          </CardAction>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <p className="text-base whitespace-pre-line">{question.prompt}</p>
          {question.hint ? (
            <p className="text-sm whitespace-pre-line text-muted-foreground">{question.hint}</p>
          ) : null}
          {question.options.length > 0 ? (
            <div className="grid gap-2 sm:grid-cols-2">
              {question.options.map((option) => (
                <Button
                  key={option}
                  type="button"
                  variant={
                    state.answer && option === question.answer
                      ? "default"
                      : state.answer?.picked === option
                        ? "destructive"
                        : "outline"
                  }
                  disabled={state.answer !== null}
                  // Options are lines from the history, so they read as text, not as button labels.
                  className="h-auto justify-start py-2 text-left text-sm font-normal tracking-normal whitespace-normal normal-case disabled:opacity-100"
                  onClick={() => answer(option)}
                >
                  {option}
                </Button>
              ))}
            </div>
          ) : (
            <SpellingForm key={state.turn} disabled={state.answer !== null} onSubmit={answer} />
          )}
          {state.answer ? (
            <div className="flex flex-wrap items-center gap-4">
              <p role="status" className="text-sm">
                {state.answer.correct ? (
                  "Правильно."
                ) : (
                  <>
                    Неправильно, правильна відповідь — «
                    <span className="font-medium">{question.answer}</span>». Питання повториться
                    наприкінці.
                  </>
                )}
              </p>
              <Button type="button" autoFocus onClick={next}>
                Далі
              </Button>
            </div>
          ) : null}
        </CardContent>
        <CardFooter>
          <Button type="button" variant="ghost" size="sm" onClick={() => setState(menu)}>
            Завершити гру
          </Button>
        </CardFooter>
      </Card>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {state.error ? (
        <Alert variant="destructive">
          <AlertTitle>Не вдалося почати гру</AlertTitle>
          <AlertDescription>{state.error}</AlertDescription>
        </Alert>
      ) : null}
      <p className="text-sm text-muted-foreground">
        Ігри складаються з вашої історії перекладів і пояснених слів. Раунд — до 10 питань;
        помилки повторюються наприкінці.
      </p>
      <ItemGroup>
        {(Object.keys(modes) as GameMode[]).map((mode) => {
          const { title, description, icon: Icon } = modes[mode];
          return (
            <Item key={mode} variant="outline">
              <ItemMedia variant="icon">
                <Icon aria-hidden="true" />
              </ItemMedia>
              <ItemContent>
                <ItemTitle>{title}</ItemTitle>
                <ItemDescription>{description}</ItemDescription>
              </ItemContent>
              <ItemActions>
                <Button
                  type="button"
                  variant="outline"
                  disabled={state.loading !== null}
                  onClick={() => void start(mode)}
                >
                  Грати
                </Button>
              </ItemActions>
            </Item>
          );
        })}
      </ItemGroup>
    </div>
  );
}

function SpellingForm({
  disabled,
  onSubmit,
}: {
  disabled: boolean;
  onSubmit: (value: string) => void;
}) {
  const [value, setValue] = useState("");

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (value.trim()) onSubmit(value);
  }

  return (
    <form className="flex gap-2" onSubmit={submit}>
      <Input
        aria-label="Слово мовою оригіналу"
        value={value}
        disabled={disabled}
        autoFocus
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => setValue(event.target.value)}
      />
      <Button type="submit" disabled={disabled || !value.trim()}>
        Перевірити
      </Button>
    </form>
  );
}
