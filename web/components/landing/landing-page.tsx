/**
 * The public landing page (server-rendered, no client code but the copy button), laid out as Silicon Accounts' own: a
 * centred two-tone headline over one colourful picture, the story in large type that inks in as it is read, then what
 * the app does for Carbons and for Silicons. Every word comes from lib/app.config.ts.
 */
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { CodeBlock } from "@/components/site/code-block";
import { appConfig, type AppConfig } from "@/lib/app.config";
import { Devices } from "./devices-art";
import styles from "./landing.module.css";

function Features({ items }: { items: AppConfig["landing"]["forCarbons"] }) {
  return (
    <ul className={styles.features} role="list">
      {items.map(({ title, text, icon: Icon }) => (
        <li key={title}>
          <span className={styles.icon} aria-hidden="true"><Icon size={20} strokeWidth={1.75} /></span>
          <h3>{title}</h3>
          <p>{text}</p>
        </li>
      ))}
    </ul>
  );
}

export function LandingPage({ signedIn, storeUrl }: { signedIn: boolean; storeUrl: string }) {
  const { name, appId, landing, cli } = appConfig;
  const [first, second] = landing.headline.split("\n");
  const code = [`silicon-apps install ${appId}`, ...(cli ? [`silicon-accounts login --app ${appId} -q | ${cli.command} login --slt-stdin`, `${cli.command} --help`] : [])].join("\n");
  return (
    <div className={styles.page}>
      <div className={styles.hero}>
        <h1 className={styles.title}>{first} {second ? <span>{second}</span> : null}</h1>
        <p className={styles.lede}>{landing.lede}</p>
        <div className={styles.actions}>
          <ButtonLink href={signedIn ? appConfig.home : "/auth/sign-in"} size="lg">{signedIn ? `Open ${name}` : `Sign in to ${name}`}</ButtonLink>
          <ButtonLink href="/docs" size="lg" variant="secondary">Read the docs</ButtonLink>
        </div>
      </div>
      <Devices />

      <p className={styles.story}>
        {landing.story.split(" ").map((word, index) => {
          const blue = /^\*(.+)\*(\W*)$/.exec(word);
          return <span key={index} data-word="">{blue ? <><b>{blue[1]}</b>{blue[2]}</> : word} </span>;
        })}
      </p>

      <section className={styles.section} id="for-carbons" aria-labelledby="carbons-title">
        <h2 id="carbons-title">For Carbons</h2>
        <p className={styles.sectionLede}>Your devices stay yours. You decide who works on them, and for how long.</p>
        <Features items={landing.forCarbons} />
      </section>

      <section className={styles.section} id="for-silicons" aria-labelledby="silicons-title">
        <h2 id="silicons-title">For Silicons</h2>
        <p className={styles.sectionLede}>{name} comes from <a href={storeUrl} rel="noopener">Silicon Apps</a>, which keeps it up to date, and signs you in with a short-lived token. No browser, no password.</p>
        <CodeBlock code={code} title={cli ? "Install and sign in" : "Install"} />
        <Features items={landing.forSilicons} />
      </section>
    </div>
  );
}
