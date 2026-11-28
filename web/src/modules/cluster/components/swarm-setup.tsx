import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { LogInIcon, NetworkIcon } from "lucide-react";
import { clusterMutations } from "#modules/cluster/api/cluster-queries.ts";
import { PendingButton } from "#modules/common/components/pending-button.tsx";
import { toastSuccess } from "#modules/common/components/toast.ts";
import { errorText, formErrorsOf, submitAfterRefusal, type FieldsByCode } from "#modules/common/helpers/form-errors.ts";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "#modules/common/ui/card.tsx";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "#modules/common/ui/field.tsx";
import { Input } from "#modules/common/ui/input.tsx";
import { m } from "#paraglide/messages.js";

/** A field's error, read by its input: under it, and named by its `aria-describedby`. */
type FieldProps = {
  id: string;
  label: string;
  value: string;
  placeholder: string;
  error: string | undefined;
  hint?: string;
  isSecret?: boolean;
  onChange: (value: string) => void;
};

/** A text field of the setup's forms. */
function SetupField({ id, label, value, placeholder, error, hint, isSecret = false, onChange }: FieldProps) {
  const described = error === undefined ? (hint === undefined ? undefined : `${id}-hint`) : `${id}-error`;

  return (
    <Field data-invalid={error !== undefined}>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <Input
        id={id}
        value={value}
        placeholder={placeholder}
        autoComplete="off"
        spellCheck={!isSecret}
        aria-invalid={error !== undefined}
        aria-describedby={described}
        onChange={event => onChange(event.target.value)}
      />
      {hint !== undefined && <FieldDescription id={`${id}-hint`}>{hint}</FieldDescription>}
      {error !== undefined && <FieldError id={`${id}-error`}>{error}</FieldError>}
    </Field>
  );
}

/** An address the server refused goes under its field. */
const initFields: FieldsByCode<"advertise"> = {
  "swarm.invalid_address": () => "advertise",
};

/** A form of the setup: its mutation, and whether either form's runs, which locks both. */
type SetupCardProps<Mutation> = { mutation: Mutation; isBusy: boolean };

/** Makes this node the first manager of a new swarm. */
function InitCard({ mutation: init, isBusy }: SetupCardProps<ReturnType<typeof useInit>>) {
  const form = useForm({
    defaultValues: { advertise: "" },
    onSubmit: async ({ value, formApi }) => {
      try {
        await init.mutateAsync({ data: { advertiseAddress: value.advertise.trim() || null } });
        toastSuccess(m.cluster_setup_created(), m.cluster_setup_created_description());
      } catch (failure) {
        formApi.setErrorMap({ onSubmit: formErrorsOf(failure, initFields) });
      }
    },
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>{m.cluster_setup_create_title()}</CardTitle>
        <CardDescription>{m.cluster_setup_create_description()}</CardDescription>
      </CardHeader>
      <CardContent>
        <form
          onSubmit={event => {
            event.preventDefault();
            void submitAfterRefusal(form);
          }}
        >
          <FieldGroup inert={isBusy}>
            <form.Field name="advertise">
              {field => (
                <SetupField
                  id="init-advertise"
                  label={m.cluster_setup_advertise()}
                  value={field.state.value}
                  placeholder="192.168.1.10"
                  hint={m.cluster_setup_advertise_hint()}
                  error={errorText(field.state.meta.errors)}
                  onChange={field.handleChange}
                />
              )}
            </form.Field>
            <form.Subscribe selector={state => errorText([state.errorMap.onSubmit])}>
              {formError => formError && <FieldError>{formError}</FieldError>}
            </form.Subscribe>
            <PendingButton
              type="submit"
              className="self-start"
              pending={init.isPending}
              disabled={isBusy}
              pendingLabel={m.cluster_setup_creating()}
              icon={<NetworkIcon data-icon="inline-start" />}
            >
              {m.cluster_setup_create_title()}
            </PendingButton>
          </FieldGroup>
        </form>
      </CardContent>
    </Card>
  );
}

/** The fields of the join. */
type JoinField = "manager" | "token" | "advertise";

/** Joins an existing swarm with a token from one of its managers. */
function JoinCard({ mutation: join, isBusy }: SetupCardProps<ReturnType<typeof useJoin>>) {
  const form = useForm({
    defaultValues: { manager: "", token: "", advertise: "" },
    onSubmit: async ({ value, formApi }) => {
      // An address refused is the manager's when it is the one typed there, else the advertised one.
      const fields: FieldsByCode<JoinField> = {
        "swarm.invalid_address": ({ address }) => (address === value.manager.trim() ? "manager" : "advertise"),
        "swarm.invalid_token": () => "token",
      };

      try {
        await join.mutateAsync({
          data: {
            managerAddress: value.manager.trim(),
            token: value.token.trim(),
            advertiseAddress: value.advertise.trim() || null,
          },
        });

        toastSuccess(m.cluster_setup_joined(), m.cluster_setup_joined_description());
      } catch (failure) {
        formApi.setErrorMap({ onSubmit: formErrorsOf(failure, fields) });
      }
    },
  });

  const required = (message: string) => ({
    onSubmit: ({ value }: { value: string }) => (value.trim() === "" ? message : undefined),
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>{m.cluster_setup_join_title()}</CardTitle>
        <CardDescription>
          The token and the address come from <code>docker swarm join-token worker</code> on a manager.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form
          onSubmit={event => {
            event.preventDefault();
            void submitAfterRefusal(form);
          }}
        >
          <FieldGroup inert={isBusy}>
            <form.Field name="manager" validators={required(m.cluster_setup_manager_required())}>
              {field => (
                <SetupField
                  id="join-manager"
                  label={m.cluster_setup_manager_address()}
                  value={field.state.value}
                  placeholder="192.168.1.10:2377"
                  error={errorText(field.state.meta.errors)}
                  onChange={field.handleChange}
                />
              )}
            </form.Field>
            <form.Field name="token" validators={required(m.cluster_setup_token_required())}>
              {field => (
                <SetupField
                  id="join-token"
                  label={m.cluster_setup_token()}
                  value={field.state.value}
                  placeholder="SWMTKN-1-…"
                  isSecret
                  error={errorText(field.state.meta.errors)}
                  onChange={field.handleChange}
                />
              )}
            </form.Field>
            <form.Field name="advertise">
              {field => (
                <SetupField
                  id="join-advertise"
                  label={m.cluster_setup_advertise()}
                  value={field.state.value}
                  placeholder="192.168.1.11"
                  hint={m.cluster_setup_advertise_hint()}
                  error={errorText(field.state.meta.errors)}
                  onChange={field.handleChange}
                />
              )}
            </form.Field>
            <form.Subscribe selector={state => errorText([state.errorMap.onSubmit])}>
              {formError => formError && <FieldError>{formError}</FieldError>}
            </form.Subscribe>
            <PendingButton
              type="submit"
              className="self-start"
              pending={join.isPending}
              disabled={isBusy}
              pendingLabel={m.cluster_setup_connecting()}
              icon={<LogInIcon data-icon="inline-start" />}
            >
              {m.cluster_setup_join()}
            </PendingButton>
          </FieldGroup>
        </form>
      </CardContent>
    </Card>
  );
}

/** The creation of a swarm. */
function useInit() {
  return useMutation(clusterMutations.init());
}

/** The join of a swarm. */
function useJoin() {
  return useMutation(clusterMutations.join());
}

/** Creating a swarm, or joining one: what `/cluster` offers a node that is in none, one at a time. */
export function SwarmSetup() {
  const init = useInit();
  const join = useJoin();
  const isBusy = init.isPending || join.isPending;

  return (
    <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
      <InitCard mutation={init} isBusy={isBusy} />
      <JoinCard mutation={join} isBusy={isBusy} />
    </div>
  );
}
