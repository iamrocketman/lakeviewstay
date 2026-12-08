import { PropertyEditor } from "./PropertyEditor";

export const metadata = { title: "Edit property" };

export default async function Page({ params }: PageProps<"/admin/properties/[id]">) {
  const { id } = await params;
  return <PropertyEditor id={id} />;
}
