import { type SdkStatus, sdks } from "@/lib/sdks";

const STATUS_LABEL: Record<SdkStatus, string> = {
  planned: "Planned",
  preview: "Preview",
  stable: "Stable",
};

/** The table on /docs/sdks: each SDK, its status, package name and install command. */
export function SdkTable() {
  return (
    <table>
      <thead>
        <tr>
          <th scope="col">Language</th>
          <th scope="col">Status</th>
          <th scope="col">Package</th>
          <th scope="col">Install</th>
        </tr>
      </thead>
      <tbody>
        {sdks.map((sdk) => (
          <tr key={sdk.id}>
            <th scope="row">
              <a href={`/docs/sdks/${sdk.id}`}>{sdk.label}</a>
            </th>
            <td>{STATUS_LABEL[sdk.status]}</td>
            <td>{sdk.packageName ? <code>{sdk.packageName}</code> : "None yet"}</td>
            <td>
              {sdk.install ? <code>{sdk.install}</code> : null}
              {sdk.installNote ? (
                <>
                  {sdk.install ? <br /> : null}
                  {sdk.installNote}
                </>
              ) : null}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
