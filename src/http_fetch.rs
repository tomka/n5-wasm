use std::fmt::Write;
use std::str::FromStr;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Request,
    RequestInit,
    RequestMode,
    Response,
};

use super::*;


const ATTRIBUTES_FILE: &str = "attributes.json";

enum GlobalProxy {
    Window(web_sys::Window),
    WorkerGlobalScope(web_sys::WorkerGlobalScope),
}

impl GlobalProxy {
    fn fetch_with_request(&self, request: &Request) -> Promise {
        match self {
            GlobalProxy::Window(window) => window.fetch_with_request(request),
            GlobalProxy::WorkerGlobalScope(scope) => scope.fetch_with_request(request),
        }
    }
}

fn self_() -> Result<GlobalProxy, JsValue> {
    let global = js_sys::global();
    if js_sys::eval("typeof WorkerGlobalScope !== 'undefined'")?.as_bool().unwrap() {
        Ok(global.dyn_into::<web_sys::WorkerGlobalScope>().map(GlobalProxy::WorkerGlobalScope)?)
    }
    else {
        Ok(global.dyn_into::<web_sys::Window>().map(GlobalProxy::Window)?)
    }
}


#[wasm_bindgen]
#[derive(Clone)]
pub struct N5HTTPFetch {
    base_path: String,
    /// Additional fetch options used for all requests of this reader, e.g.
    /// credentials, an `AbortSignal` or a priority hint.
    request_init: Option<RequestInit>,
}

impl N5HTTPFetch {
    async fn fetch(&self, path_name: &str) -> Result<Response, Error> {
        self.fetch_with_method(path_name, "GET").await
    }

    async fn fetch_with_method(&self, path_name: &str, method: &str) -> Result<Response, Error> {
        let request_options = RequestInit::new();
        request_options.set_mode(RequestMode::Cors);
        if let Some(request_init) = &self.request_init {
            js_sys::Object::assign(&request_options, request_init);
        }
        request_options.set_method(method);

        let req = Request::new_with_str_and_init(
            &format!("{}/{}", &self.base_path, path_name),
            &request_options).map_err(convert_jsvalue_error)?;

        let req_promise = self_().map_err(convert_jsvalue_error)?.fetch_with_request(&req);

        JsFuture::from(req_promise).await
            .and_then(|resp_value| resp_value.dyn_into::<Response>())
            .map_err(convert_jsvalue_error)
    }

    async fn fetch_json(&self, path_name: &str) -> Result<JsValue, Error> {
        let resp = self.fetch(path_name).await?;
        let json = resp.json().map_err(convert_jsvalue_error)?;

        JsFuture::from(json).await.map_err(convert_jsvalue_error)
    }

    async fn get_attributes(&self, path_name: &str) -> Result<serde_json::Value, Error> {
        let path = self.get_dataset_attributes_path(path_name);

        from_js(self.fetch_json(&path).await?)
    }

    fn relative_block_path(&self, path_name: &str, grid_position: &[u64]) -> String {
        let mut block_path = path_name.to_owned();
        for coord in grid_position {
            write!(block_path, "/{}", coord).unwrap();
        }

        block_path
    }

    fn get_dataset_attributes_path(&self, path_name: &str) -> String {
        if path_name.is_empty() {
            ATTRIBUTES_FILE.to_owned()
        } else {
            format!("{}/{}", path_name, ATTRIBUTES_FILE)
        }
    }
}

#[wasm_bindgen]
impl N5HTTPFetch {
    /// Open the N5 container at the passed in URL. The optional fetch
    /// options are used for all requests of this reader, including the
    /// version check. For instance `{credentials: 'include'}` sends cookies
    /// and HTTP authentication to servers that need them.
    pub fn open(base_path: &str, request_init: Option<RequestInit>) -> Promise {
        let reader = N5HTTPFetch {
            base_path: base_path.into(),
            request_init,
        };

        future_to_promise(async move {
            let version = N5AsyncReader::get_version(&reader).await?;

            if !n5::is_version_compatible(&n5::VERSION, &version) {
                return Err(Error::new(ErrorKind::Other, "TODO: Incompatible version"))
            }

            Ok(JsValue::from(reader))
        })
    }

    /// Get a copy of this reader whose requests use the passed in fetch
    /// options in addition to the reader's options. This allows for instance
    /// to cancel block requests with an `AbortSignal` (`{signal}`) or to give
    /// the browser a priority hint (`{priority: 'low'}`). Request futures
    /// don't reference the reader, so the copy can be freed right after use.
    pub fn with_request_init(&self, request_init: RequestInit) -> N5HTTPFetch {
        let merged = js_sys::Object::new();
        if let Some(defaults) = &self.request_init {
            js_sys::Object::assign(&merged, defaults);
        }
        js_sys::Object::assign(&merged, &request_init);

        N5HTTPFetch {
            base_path: self.base_path.clone(),
            request_init: Some(merged.unchecked_into()),
        }
    }
}

/// Delegations to expose N5PromiseReader trait to WASM.
#[wasm_bindgen]
impl N5HTTPFetch {
    pub fn get_version(&self) -> Promise {
        N5PromiseReader::get_version(self)
    }

    pub fn get_dataset_attributes(&self, path_name: &str) -> Promise {
        N5PromiseReader::get_dataset_attributes(self, path_name)
    }

    pub fn exists(&self, path_name: &str) -> Promise {
        N5PromiseReader::exists(self, path_name)
    }

    pub fn dataset_exists(&self, path_name: &str) -> Promise {
        N5PromiseReader::dataset_exists(self, path_name)
    }

    pub fn read_block(
        &self,
        path_name: &str,
        data_attrs: &wrapped::DatasetAttributes,
        grid_position: Vec<u64>,
    ) -> Promise {
        N5PromiseReader::read_block(self, path_name, data_attrs, grid_position)
    }

    pub fn list_attributes(&self, path_name: &str) -> Promise {
        N5PromiseReader::list_attributes(self, path_name)
    }

    pub fn block_etag(
        &self,
        path_name: &str,
        data_attrs: &wrapped::DatasetAttributes,
        grid_position: Vec<u64>,
    ) -> Promise {
        N5PromiseEtagReader::block_etag(
            self, path_name, data_attrs, grid_position)
    }

    pub fn read_block_with_etag(
        &self,
        path_name: &str,
        data_attrs: &wrapped::DatasetAttributes,
        grid_position: Vec<u64>
    ) -> Promise {
        N5PromiseEtagReader::read_block_with_etag(
            self, path_name, data_attrs, grid_position)
    }
}

impl N5AsyncReader for N5HTTPFetch {
    async fn get_version(&self) -> Result<n5::Version, Error> {
        let attr = self.get_attributes("").await?;
        let ver = attr.get(n5::VERSION_ATTRIBUTE_KEY)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "Not an N5 root"))?;

        n5::Version::from_str(ver.as_str().unwrap_or(""))
            .map_err(|error| Error::new(ErrorKind::InvalidData, format!("{:?}", error)))
    }

    async fn get_dataset_attributes(&self, path_name: &str) ->
            Result<n5::DatasetAttributes, Error> {

        let path = self.get_dataset_attributes_path(path_name);

        from_js(self.fetch_json(&path).await?)
    }

    async fn exists(&self, path_name: &str) -> Result<bool, Error> {
        Ok(self.fetch(path_name).await?.ok())
    }

    // Override the default N5AsyncReader impl to not require the GET on the
    // dataset directory path to be 200.
    async fn dataset_exists(&self, path_name: &str) -> Result<bool, Error> {
        let path = self.get_dataset_attributes_path(path_name);
        N5AsyncReader::exists(self, &path).await
    }

    async fn read_block<T>(
        &self,
        path_name: &str,
        data_attrs: &DatasetAttributes,
        grid_position: GridCoord,
    ) -> Result<Option<VecDataBlock<T>>, Error>
        where VecDataBlock<T>: DataBlock<T> + n5::ReadableDataBlock,
            T: ReflectedType,
    {
        let maybe_block = N5AsyncEtagReader::read_block_with_etag(
            self, path_name, data_attrs, grid_position).await?;

        Ok(maybe_block.map(|(block, _etag)| block))
    }

    async fn list(&self, _path_name: &str) -> Result<Vec<String>, Error> {
        // TODO: Not implemented because remote paths are not listable.
        unimplemented!()
    }

    async fn list_attributes(
        &self,
        path_name: &str,
    ) -> Result<serde_json::Value, Error> {

        self.get_attributes(path_name).await
    }
}

impl N5AsyncEtagReader for N5HTTPFetch {
    async fn block_etag(
        &self,
        path_name: &str,
        _data_attrs: &DatasetAttributes,
        grid_position: GridCoord,
    ) -> Result<Option<String>, Error> {
        let block_path = self.relative_block_path(path_name, &grid_position);

        let resp = self.fetch_with_method(&block_path, "HEAD").await?;

        if resp.ok() {
            Ok(resp.headers().get("ETag").unwrap_or(None))
        } else {
            Ok(None)
        }
    }

    async fn read_block_with_etag<T>(
        &self,
        path_name: &str,
        data_attrs: &DatasetAttributes,
        grid_position: GridCoord,
    ) -> Result<Option<(VecDataBlock<T>, Option<String>)>, Error>
            where VecDataBlock<T>: DataBlock<T> + n5::ReadableDataBlock,
                T: ReflectedType,
    {
        let block_path = self.relative_block_path(path_name, &grid_position);

        let resp = self.fetch(&block_path).await?;

        if !resp.ok() {
            return Ok(None);
        }

        let etag: Option<String> = resp.headers().get("ETag").unwrap_or(None);
        let arrbuff_value = JsFuture::from(resp.array_buffer().map_err(convert_jsvalue_error)?)
            .await
            .map_err(convert_jsvalue_error)?;
        let typebuff: js_sys::Uint8Array = js_sys::Uint8Array::new(&arrbuff_value);
        let buff = typebuff.to_vec();

        let block = <n5::DefaultBlock as n5::DefaultBlockReader<T, &[u8]>>::read_block(
            &buff,
            data_attrs,
            grid_position)?;

        Ok(Some((block, etag)))
    }
}
